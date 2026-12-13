//! A pasta onde o instalador põe o Baiacu NFS-e ou o Baiacu NFS-e Server.
//!
//! Os dois rodam serviços do Windows a partir dessa pasta: o de atualização do Baiacu (conta do
//! sistema), o de dados e o do servidor. Por isso só o Windows e os administradores podem alterar
//! a pasta, os arquivos dela e as pastas acima dela: quem renomeia uma pasta acima troca a pasta
//! do programa inteira por outra, com os arquivos que quiser.
//!
//! - `conferir`: o instalador recusa uma pasta que outros usuários possam alterar, renomear ou
//!   apagar, ou que se misture com a outra instalação ou com o database do servidor.
//! - `proteger`: fora de Arquivos de Programas, o instalador tira a herança da pasta escolhida e
//!   deixa só o Windows e os administradores alterarem; os usuários leem e executam.
//! - `e_a_instalada`: os serviços só aceitam a pasta que o instalador registrou no HKLM (só
//!   administradores gravam) ou a padrão em Arquivos de Programas, das versões anteriores.
use std::{
    ffi::{OsStr, OsString, c_void},
    fs,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf},
    ptr::{null, null_mut},
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, LUID, LocalFree},
    Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        AdjustTokenPrivileges, Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetNamedSecurityInfoW, ProgressInvokeNever, SE_FILE_OBJECT,
            TreeResetNamedSecurityInfoW,
        },
        DACL_SECURITY_INFORMATION, GetAce, GetAclInformation, GetSecurityDescriptorDacl,
        GetSecurityDescriptorOwner, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
        OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        PSID, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    },
    Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW},
    System::{
        Com::CoTaskMemFree,
        Registry::{
            HKEY, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
            RRF_SUBKEY_WOW6464KEY, RegCloseKey, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW,
        },
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
    UI::Shell::{FOLDERID_ProgramData, FOLDERID_UserProfiles, FOLDERID_Windows, SHGetKnownFolderPath},
};

use crate::Result;

/// O que está sendo instalado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Produto {
    Baiacu,
    Servidor,
}

impl Produto {
    /// O nome usado na linha de comando do instalador.
    pub fn de(texto: &str) -> Option<Self> {
        match texto {
            "baiacu" => Some(Self::Baiacu),
            "servidor" => Some(Self::Servidor),
            _ => None,
        }
    }

    fn nome(self) -> &'static str {
        match self {
            Self::Baiacu => "Baiacu NFS-e",
            Self::Servidor => "Baiacu NFS-e Server",
        }
    }

    /// Chave do HKLM onde o instalador grava a pasta escolhida (valor `Pasta`).
    pub fn chave(self) -> &'static str {
        match self {
            Self::Baiacu => r"SOFTWARE\Baiacu NFS-e",
            Self::Servidor => r"SOFTWARE\Baiacu NFS-e Server",
        }
    }

    /// A pasta padrão dentro de Arquivos de Programas.
    fn pasta_padrao(self) -> &'static str {
        match self {
            Self::Baiacu => "Baiacu NFS-e",
            Self::Servidor => "Baiacu NFS-e Server",
        }
    }

    /// O executável que marca a pasta do produto.
    fn exe(self) -> &'static str {
        match self {
            Self::Baiacu => crate::EXE,
            Self::Servidor => "baiacu_servico.exe",
        }
    }

    fn tem_o_exe(self, pasta: &Path) -> bool {
        pasta.join(self.exe()).is_file()
    }

    fn outro(self) -> Self {
        match self {
            Self::Baiacu => Self::Servidor,
            Self::Servidor => Self::Baiacu,
        }
    }
}

fn largo(texto: &OsStr) -> Vec<u16> {
    texto.encode_wide().chain([0]).collect()
}

/// Sem o prefixo `\\?\` que `canonicalize` põe, para mostrar e comparar.
fn comum(caminho: PathBuf) -> PathBuf {
    match caminho.to_str().and_then(|texto| texto.strip_prefix(r"\\?\")) {
        Some(resto) if resto.as_bytes().get(1) == Some(&b':') => PathBuf::from(resto),
        _ => caminho,
    }
}

/// As partes do caminho em minúsculas, para comparar como o Windows compara.
fn partes(caminho: &Path) -> Vec<String> {
    caminho
        .components()
        .filter(|c| !matches!(c, Component::RootDir | Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// `a` é `b` ou fica dentro de `b`.
fn dentro(a: &Path, b: &Path) -> bool {
    let (a, b) = (partes(a), partes(b));
    !b.is_empty() && a.len() >= b.len() && a[..b.len()] == b[..]
}

fn mesma(a: &Path, b: &Path) -> bool {
    partes(a) == partes(b)
}

fn sobrepoe(a: &Path, b: &Path) -> bool {
    dentro(a, b) || dentro(b, a)
}

/// Pasta registrada pelo instalador no HKLM.
pub fn registrada(produto: Produto) -> Option<PathBuf> {
    texto_registrado(produto, "Pasta").map(PathBuf::from)
}

/// Versão do último instalador que rodou neste computador (valor `Instalador`, gravado pelo
/// instalador; a atualização pelo botão não muda). `None` em instalações anteriores a ele.
pub fn versao_do_instalador(produto: Produto) -> Option<String> {
    texto_registrado(produto, "Instalador").filter(|v| crate::version(v).is_ok())
}

/// Um texto da chave do produto no HKLM (só administradores gravam nela).
fn texto_registrado(produto: Produto, nome: &str) -> Option<String> {
    let chave = largo(OsStr::new(produto.chave()));
    let valor = largo(OsStr::new(nome));
    let flags = RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY;
    let mut tamanho = 0u32;
    // SAFETY: consulta só o tamanho; os ponteiros de texto terminam em NUL.
    let r = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, chave.as_ptr(), valor.as_ptr(), flags, null_mut(), null_mut(), &mut tamanho)
    };
    if r != 0 || tamanho < 4 {
        return None;
    }
    let mut texto = vec![0u16; tamanho as usize / 2 + 1];
    let mut bytes = (texto.len() * 2) as u32;
    // SAFETY: o buffer tem `bytes` bytes.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            chave.as_ptr(),
            valor.as_ptr(),
            flags,
            null_mut(),
            texto.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if r != 0 {
        return None;
    }
    let fim = texto.iter().position(|&c| c == 0).unwrap_or(texto.len());
    let lido = OsString::from_wide(&texto[..fim]).to_string_lossy().trim().to_string();
    (!lido.is_empty()).then_some(lido)
}

fn arquivos_de_programas() -> Option<PathBuf> {
    std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(PathBuf::from)
}

/// A pasta padrão, em Arquivos de Programas.
pub fn padrao(produto: Produto) -> Option<PathBuf> {
    arquivos_de_programas().map(|base| base.join(produto.pasta_padrao()))
}

/// As pastas em que o instalador pode ter posto o produto: a registrada no HKLM e, no Baiacu
/// instalado antes de o instalador registrar a pasta, a padrão em Arquivos de Programas. O
/// servidor sempre teve a pasta registrada.
fn conhecidas(produto: Produto) -> impl Iterator<Item = PathBuf> {
    let padrao = match produto {
        Produto::Baiacu => padrao(produto),
        Produto::Servidor => None,
    };
    [registrada(produto), padrao].into_iter().flatten()
}

/// Onde o produto está instalado neste computador, se estiver.
pub fn instalado(produto: Produto) -> Option<PathBuf> {
    conhecidas(produto).find(|pasta| produto.tem_o_exe(pasta))
}

/// `pasta` é a pasta onde o instalador pôs o produto.
pub fn e_a_instalada(pasta: &Path, produto: Produto) -> bool {
    let Ok(atual) = pasta.canonicalize().map(comum) else {
        return false;
    };
    conhecidas(produto)
        .filter_map(|p| p.canonicalize().ok().map(comum))
        .any(|p| mesma(&p, &atual))
}

fn pasta_conhecida(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    let mut caminho = null_mut();
    // SAFETY: o Windows devolve um texto terminado em NUL, liberado com CoTaskMemFree.
    unsafe {
        let r = SHGetKnownFolderPath(id, 0, null_mut(), &mut caminho);
        if r < 0 || caminho.is_null() {
            CoTaskMemFree(caminho.cast());
            return None;
        }
        let tamanho = (0..).take_while(|&i| *caminho.add(i) != 0).count();
        let pasta = OsString::from_wide(std::slice::from_raw_parts(caminho, tamanho));
        CoTaskMemFree(caminho.cast());
        Some(PathBuf::from(pasta))
    }
}

/// A pasta que guarda o database do servidor, lida da configuração dele.
fn database_do_servidor() -> Option<PathBuf> {
    let arquivo = pasta_conhecida(&FOLDERID_ProgramData)?
        .join("Baiacu NFS-e Server")
        .join("servidor.json");
    let dados: serde_json::Value = serde_json::from_slice(&fs::read(arquivo).ok()?).ok()?;
    dados["raiz"].as_str().filter(|r| !r.is_empty()).map(PathBuf::from)
}

// --------------------------------------------------------------------------------------------- //
// Permissões das pastas acima
// --------------------------------------------------------------------------------------------- //
const DELETE: u32 = 0x0001_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const WRITE_OWNER: u32 = 0x0008_0000;
const FILE_DELETE_CHILD: u32 = 0x0000_0040;
const GENERIC_ALL: u32 = 0x1000_0000;
const INHERIT_ONLY_ACE: u8 = 0x08;
const CONTAINER_INHERIT_ACE: u8 = 0x02;

/// Quem pode alterar as pastas acima sem risco: o Windows, os administradores e o
/// TrustedInstaller. "Criador proprietário" e "Direitos do proprietário" valem para o dono, que é
/// conferido à parte.
const CONFIAVEIS: [&str; 5] = [
    "S-1-5-18",
    "S-1-5-32-544",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
    "S-1-3-0",
    "S-1-3-4",
];

/// Direitos que deixam trocar o que está dentro: apagar ou renomear a pasta, apagar o que está
/// nela e mudar as permissões ou o dono. Um disco inteiro não se renomeia.
fn direitos_perigosos(raiz: bool) -> u32 {
    WRITE_DAC | WRITE_OWNER | FILE_DELETE_CHILD | GENERIC_ALL | if raiz { 0 } else { DELETE }
}

fn texto_do_sid(sid: PSID) -> Option<String> {
    let mut texto = null_mut();
    // SAFETY: `sid` vem de um descritor válido; o texto é liberado com LocalFree.
    unsafe {
        if ConvertSidToStringSidW(sid, &mut texto) == 0 || texto.is_null() {
            return None;
        }
        let tamanho = (0..).take_while(|&i| *texto.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(texto, tamanho));
        LocalFree(texto.cast());
        Some(s)
    }
}

fn confiavel(sid: PSID) -> bool {
    texto_do_sid(sid).is_some_and(|s| CONFIAVEIS.contains(&s.as_str()))
}

/// Um descritor de segurança alocado pelo Windows (liberado com LocalFree).
struct Descritor(PSECURITY_DESCRIPTOR);

impl Drop for Descritor {
    fn drop(&mut self) {
        // SAFETY: o descritor veio do Windows, alocado com LocalAlloc.
        unsafe { LocalFree(self.0) };
    }
}

impl Descritor {
    fn de_sddl(sddl: &str) -> Result<Self> {
        let texto = largo(OsStr::new(sddl));
        let mut sd = null_mut();
        // SAFETY: SDDL terminado em NUL; o Windows aloca o descritor.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(texto.as_ptr(), 1, &mut sd, null_mut()) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(Self(sd))
    }

    /// Dono e permissões de um arquivo ou pasta. `Ok(None)` quando não existe.
    fn da_pasta(pasta: &Path) -> std::io::Result<Option<Self>> {
        let nome = largo(pasta.as_os_str());
        let mut sd = null_mut();
        // SAFETY: os ponteiros de saída são opcionais; o descritor é liberado no Drop.
        let r = unsafe {
            GetNamedSecurityInfoW(
                nome.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut sd,
            )
        };
        match r {
            0 => Ok(Some(Self(sd))),
            2 | 3 => Ok(None),
            outro => Err(std::io::Error::from_raw_os_error(outro as i32)),
        }
    }

    fn dono(&self) -> PSID {
        let mut dono = null_mut();
        let mut padrao = 0;
        // SAFETY: descritor válido.
        unsafe { GetSecurityDescriptorOwner(self.0, &mut dono, &mut padrao) };
        dono
    }

    /// `None` quando não há lista de permissões (todos podem tudo).
    fn dacl(&self) -> Option<*mut ACL> {
        let (mut presente, mut dacl, mut padrao) = (0, null_mut(), 0);
        // SAFETY: descritor válido.
        let ok = unsafe { GetSecurityDescriptorDacl(self.0, &mut presente, &mut dacl, &mut padrao) };
        (ok != 0 && presente != 0 && !dacl.is_null()).then_some(dacl)
    }
}

/// O que torna uma pasta acima da instalação insegura.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Risco {
    /// Outros usuários podem renomear, apagar ou mudar as permissões desta pasta.
    NaPasta,
    /// As pastas que o instalador criar aqui dentro herdariam esses direitos.
    NasNovas,
}

/// Avalia uma pasta acima da instalação. `raiz`: é o disco; `faltam`: o instalador vai criar
/// pastas dentro dela, que herdam as permissões marcadas para subpastas.
fn avaliar(sd: &Descritor, raiz: bool, faltam: bool) -> Option<Risco> {
    let dono = sd.dono();
    if dono.is_null() || !confiavel(dono) {
        return Some(Risco::NaPasta);
    }
    let Some(dacl) = sd.dacl() else {
        return Some(Risco::NaPasta);
    };
    let mut info: ACL_SIZE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `dacl` vem do descritor; `info` tem o tamanho informado.
    let ok = unsafe {
        GetAclInformation(
            dacl,
            (&mut info as *mut ACL_SIZE_INFORMATION).cast::<c_void>(),
            size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    };
    if ok == 0 {
        return Some(Risco::NaPasta);
    }
    for i in 0..info.AceCount {
        let mut ace = null_mut();
        // SAFETY: índice dentro da contagem da lista.
        if unsafe { GetAce(dacl, i, &mut ace) } == 0 || ace.is_null() {
            return Some(Risco::NaPasta);
        }
        // SAFETY: toda entrada começa pelo cabeçalho.
        let cabecalho = unsafe { &*(ace as *const ACE_HEADER) };
        // Só as entradas que permitem (0 e a condicional, 9) dão direitos; as que negam só tiram.
        if cabecalho.AceType != 0 && cabecalho.AceType != 9 {
            continue;
        }
        // SAFETY: as duas têm o mesmo formato (cabeçalho, máscara e SID).
        let entrada = unsafe { &*(ace as *const ACCESS_ALLOWED_ACE) };
        let sid = (&entrada.SidStart as *const u32).cast_mut().cast::<c_void>();
        let na_pasta = cabecalho.AceFlags & INHERIT_ONLY_ACE == 0
            && entrada.Mask & direitos_perigosos(raiz) != 0;
        let nas_novas = faltam
            && cabecalho.AceFlags & CONTAINER_INHERIT_ACE != 0
            && entrada.Mask & direitos_perigosos(false) != 0;
        if (na_pasta || nas_novas) && !confiavel(sid) {
            return Some(if na_pasta { Risco::NaPasta } else { Risco::NasNovas });
        }
    }
    None
}

/// Confere as pastas acima de `pasta`, do disco até a de cima dela.
pub(crate) fn conferir_acima(pasta: &Path) -> std::result::Result<(), String> {
    let sugestao = "Escolha uma pasta dentro de Arquivos de Programas ou direto na raiz de um disco (por exemplo, D:\\Baiacu NFS-e).";
    let mut faltam = false;
    for acima in pasta.ancestors().skip(1) {
        let raiz = acima.parent().is_none();
        let sd = Descritor::da_pasta(acima)
            .map_err(|_| format!("Não foi possível conferir as permissões da pasta {}.", acima.display()))?;
        let Some(sd) = sd else {
            faltam = true;
            continue;
        };
        match avaliar(&sd, raiz, faltam) {
            None => {}
            Some(Risco::NaPasta) if raiz => {
                return Err(format!(
                    "Outros usuários deste computador podem alterar o disco {}. Escolha uma pasta dentro de Arquivos de Programas.",
                    acima.display()
                ));
            }
            Some(Risco::NaPasta) => {
                return Err(format!(
                    "Outros usuários deste computador podem renomear ou alterar a pasta {}, e assim trocar os arquivos do programa. {sugestao}",
                    acima.display()
                ));
            }
            Some(Risco::NasNovas) => {
                return Err(format!(
                    "As pastas criadas dentro de {} podem ser renomeadas por outros usuários deste computador, que assim trocariam os arquivos do programa. {sugestao}",
                    acima.display()
                ));
            }
        }
        faltam = false;
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------- //
// Conferência e proteção
// --------------------------------------------------------------------------------------------- //
/// Confere se `pasta` pode receber a instalação. O erro é a frase para quem instala.
pub fn conferir(pasta: &Path, produto: Produto) -> std::result::Result<(), String> {
    let texto = pasta.to_string_lossy();
    let b = texto.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Err(format!(
            "Escolha uma pasta de um disco deste computador, como C:\\Program Files\\{}.",
            produto.pasta_padrao()
        ));
    }
    let pasta = PathBuf::from(texto.trim_end_matches('\\'));
    if pasta.components().any(|c| matches!(c, Component::CurDir | Component::ParentDir)) {
        return Err("Informe o caminho completo da pasta, sem \".\" nem \"..\".".into());
    }
    let disco = PathBuf::from(format!("{}:\\", b[0] as char));
    if partes(&pasta).len() < 2 {
        return Err(format!(
            "Escolha uma pasta dentro do disco, não o disco inteiro (por exemplo, {}{}).",
            disco.display(),
            produto.pasta_padrao()
        ));
    }
    // SAFETY: texto terminado em NUL.
    let tipo = unsafe { GetDriveTypeW(largo(disco.as_os_str()).as_ptr()) };
    if tipo <= 1 {
        return Err(format!("O disco {} não existe neste computador.", disco.display()));
    }
    if tipo != 3 {
        return Err(format!(
            "O disco {} não é um disco interno deste computador. Pendrive, disco de rede ou de CD não servem.",
            disco.display()
        ));
    }
    let mut sistema = [0u16; 32];
    // SAFETY: só o nome do sistema de arquivos é pedido, no buffer informado.
    let lido = unsafe {
        GetVolumeInformationW(
            largo(disco.as_os_str()).as_ptr(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            sistema.as_mut_ptr(),
            sistema.len() as u32,
        )
    };
    let sistema = String::from_utf16_lossy(&sistema[..sistema.iter().position(|&c| c == 0).unwrap_or(0)]);
    if lido == 0 || !(sistema.eq_ignore_ascii_case("NTFS") || sistema.eq_ignore_ascii_case("ReFS")) {
        return Err(format!(
            "O disco {} não guarda permissões de acesso ({}). Escolha uma pasta num disco NTFS, como o C:.",
            disco.display(),
            if sistema.is_empty() { "sistema de arquivos desconhecido" } else { &sistema }
        ));
    }
    for parte in pasta.ancestors() {
        if let Ok(m) = fs::symlink_metadata(parte) {
            use std::os::windows::fs::MetadataExt;
            if m.file_attributes() & 0x400 != 0 || m.file_type().is_symlink() {
                return Err(format!(
                    "A pasta {} aponta para outro lugar (é um atalho ou ponto de redirecionamento). Escolha a pasta de verdade.",
                    parte.display()
                ));
            }
        }
    }
    if pasta_conhecida(&FOLDERID_Windows).is_some_and(|w| dentro(&pasta, &w)) {
        return Err("A pasta do Windows não pode receber o programa.".into());
    }
    if pasta_conhecida(&FOLDERID_UserProfiles).is_some_and(|u| dentro(&pasta, &u)) {
        return Err("Pastas de usuários (como Área de Trabalho, Documentos e Downloads) não servem: quem usa essa conta poderia trocar os arquivos do programa. Escolha uma pasta dentro de Arquivos de Programas ou direto na raiz de um disco.".into());
    }
    if pasta_conhecida(&FOLDERID_ProgramData).is_some_and(|d| dentro(&pasta, &d)) {
        return Err("A pasta ProgramData guarda os dados dos programas. Escolha uma pasta dentro de Arquivos de Programas ou direto na raiz de um disco.".into());
    }
    let bases = [arquivos_de_programas(), std::env::var_os("ProgramFiles(x86)").map(PathBuf::from)];
    if bases.iter().flatten().any(|base| mesma(&pasta, base)) {
        return Err(format!(
            "Escolha uma pasta dentro de Arquivos de Programas, como {}.",
            arquivos_de_programas().unwrap_or_default().join(produto.pasta_padrao()).display()
        ));
    }
    if let Some(atual) = instalado(produto)
        && !mesma(&atual, &pasta)
    {
        return Err(format!(
            "O {} já está instalado em {}. Para usar outra pasta, desinstale-o antes; os dados ficam guardados.",
            produto.nome(),
            atual.display()
        ));
    }
    let outro = produto.outro();
    let do_outro = instalado(outro).filter(|o| sobrepoe(&pasta, o)).or_else(|| {
        outro.tem_o_exe(&pasta).then(|| pasta.clone())
    });
    if let Some(do_outro) = do_outro {
        return Err(format!(
            "A pasta {} é do {}. O Baiacu NFS-e e o Baiacu NFS-e Server ficam em pastas separadas, uma fora da outra.",
            do_outro.display(),
            outro.nome()
        ));
    }
    if let Some(database) = database_do_servidor().filter(|d| sobrepoe(&pasta, d)) {
        return Err(format!(
            "A pasta {} guarda o database do Baiacu NFS-e Server. Escolha outra pasta para o programa.",
            database.display()
        ));
    }
    conferir_acima(&pasta)
}

fn habilitar_privilegio(nome: &str) {
    let nome = largo(OsStr::new(nome));
    // SAFETY: token do próprio processo, fechado no fim; estruturas preenchidas por inteiro.
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) == 0 {
            return;
        }
        let mut luid = LUID { LowPart: 0, HighPart: 0 };
        if LookupPrivilegeValueW(null(), nome.as_ptr(), &mut luid) != 0 {
            let privilegios = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
            };
            AdjustTokenPrivileges(token, 0, &privilegios, 0, null_mut(), null_mut());
        }
        CloseHandle(token);
    }
}

/// Protege a pasta escolhida fora de Arquivos de Programas: dono Administradores; só o Windows e
/// os administradores alteram; os usuários (e as contas dos serviços) leem e executam. O que já
/// estava dentro passa a herdar isso, sem permissões próprias.
pub fn proteger(pasta: &Path) -> Result<()> {
    crate::no_links(pasta)?;
    if !pasta.is_dir() {
        return Err(format!("A pasta {} não existe.", pasta.display()).into());
    }
    habilitar_privilegio("SeTakeOwnershipPrivilege");
    habilitar_privilegio("SeRestorePrivilege");
    let modelo = Descritor::de_sddl("O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)")?;
    let dacl = modelo.dacl().ok_or("Permissões de proteção inválidas")?;
    let nome = largo(pasta.as_os_str());
    // SAFETY: dono e lista vêm do descritor modelo, vivo até o fim da chamada.
    let r = unsafe {
        TreeResetNamedSecurityInfoW(
            nome.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            modelo.dono(),
            null_mut(),
            dacl,
            null(),
            0,
            None,
            ProgressInvokeNever,
            null(),
        )
    };
    if r != 0 {
        return Err(format!(
            "Não foi possível proteger a pasta {}: {}",
            pasta.display(),
            crate::clarear_os(&std::io::Error::from_raw_os_error(r as i32).to_string())
        )
        .into());
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------- //
// Sugestões quando a pasta escolhida é recusada
// --------------------------------------------------------------------------------------------- //
/// O AppLocker está barrando programas: há regras de executáveis e elas valem (não só registram).
/// Pelas regras padrão dele, só o que está no Windows e em Arquivos de Programas abre para quem
/// não é administrador, como os usuários e as contas dos serviços.
pub fn applocker_ativo() -> bool {
    let caminho = largo(OsStr::new(r"SOFTWARE\Policies\Microsoft\Windows\SrpV2\Exe"));
    let mut chave: HKEY = null_mut();
    // SAFETY: caminho terminado em NUL; a chave aberta é fechada no fim.
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, caminho.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut chave) != 0 {
            return false;
        }
        let mut regras = 0u32;
        let lido = RegQueryInfoKeyW(
            chave,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut regras,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        // EnforcementMode: 0 só registra (auditoria); 1, ou sem o valor, aplica as regras.
        let nome = largo(OsStr::new("EnforcementMode"));
        let (mut modo, mut bytes) = (1u32, 4u32);
        let r = RegGetValueW(chave, null(), nome.as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&mut modo as *mut u32).cast(), &mut bytes);
        if r != 0 {
            modo = 1;
        }
        RegCloseKey(chave);
        lido == 0 && regras > 0 && modo != 0
    }
}

/// O disco de um caminho como `D:\...`: `D:\`.
pub(crate) fn disco_de(pasta: &Path) -> Option<PathBuf> {
    let texto = pasta.to_string_lossy();
    let b = texto.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        .then(|| PathBuf::from(format!("{}:\\", (b[0] as char).to_ascii_uppercase())))
}

/// Pastas que podem receber a instalação no lugar de `escolhida`, já conferidas por `conferir`,
/// da mais indicada para a menos. Com o produto instalado, só a pasta dele. Senão, a padrão (em
/// Arquivos de Programas) e a pasta com o nome do programa na raiz do disco escolhido; com o
/// AppLocker barrando programas, só a padrão.
pub fn sugestoes(escolhida: &Path, produto: Produto) -> Vec<PathBuf> {
    let candidatas: Vec<PathBuf> = match instalado(produto) {
        Some(instalada) => vec![instalada],
        None => {
            let mut lista: Vec<PathBuf> = padrao(produto).into_iter().collect();
            if !applocker_ativo() {
                lista.extend(disco_de(escolhida).map(|disco| disco.join(produto.pasta_padrao())));
            }
            lista
        }
    };
    let mut boas: Vec<PathBuf> = Vec::new();
    for candidata in candidatas {
        if mesma(&candidata, escolhida) || boas.iter().any(|b| mesma(b, &candidata)) {
            continue;
        }
        if conferir(&candidata, produto).is_ok() {
            boas.push(candidata);
        }
    }
    boas
}

#[cfg(all(test, feature = "testes-locais"))]
pub(crate) fn avaliar_sddl(sddl: &str, raiz: bool, faltam: bool) -> Option<Risco> {
    avaliar(&Descritor::de_sddl(sddl).expect("SDDL"), raiz, faltam)
}
