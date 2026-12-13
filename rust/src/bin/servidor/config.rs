//! Pastas e configuração do Baiacu NFS-e Server.
//!
//! No Windows: programa em `Program Files\Baiacu NFS-e Server\baiacu_servico.exe` (o painel em
//! `painel\`); dados, logs e configuração em `ProgramData\Baiacu NFS-e Server`, protegidos para o
//! Windows, os administradores e a conta do serviço.
//!
//! No Linux (contêiner): dados, logs e configuração na pasta de `BAIACU_DADOS` (padrão `/dados`,
//! o volume do contêiner).
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
pub(super) const SERVICO: &str = "BaiacuNFSeServer";
#[cfg(windows)]
pub(super) const CONTA: &str = r"NT SERVICE\BaiacuNFSeServer";
/// Como o serviço aparece em Serviços do Windows.
#[cfg(windows)]
pub(super) const NOME_EXIBIDO: &str = "Baiacu NFSe - Server";
#[cfg(windows)]
pub(super) const PIPE: &str = r"\\.\pipe\BaiacuNFSe.Server.Admin.v1";
pub(super) const PORTA_PADRAO: u16 = 8443;
/// Porta HTTPS da aba WEB (Painel Servidor e Baiacu Cliente WEB) quando ninguém escolheu outra.
pub(super) const PORTA_WEB_PADRAO: u16 = 8444;
/// Caminho do Painel Servidor no endereço: na raiz, o link de sempre continua valendo.
pub(super) const CAMINHO_PAINEL_PADRAO: &str = "/";
/// Caminho do Baiacu no navegador (Baiacu Cliente WEB).
pub(super) const CAMINHO_BAIACU_WEB_PADRAO: &str = "/baiacu/";
/// Máximo de conexões (navegadores) do Baiacu Cliente WEB, quando ninguém escolheu outro número.
pub(super) const LIMITE_WEB_PADRAO: u16 = 20;
/// O maior máximo de conexões que os painéis aceitam.
pub(super) const LIMITE_WEB_MAXIMO: u16 = 500;
#[cfg(windows)]
const PASTA_DADOS: &str = "Baiacu NFS-e Server";

#[cfg(windows)]
fn program_data() -> io::Result<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr::null_mut};
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath},
    };
    let mut caminho = null_mut();
    // SAFETY: o Windows devolve um UTF-16 terminado em NUL e alocado pelo COM.
    unsafe {
        let resultado = SHGetKnownFolderPath(&FOLDERID_ProgramData, 0, null_mut(), &mut caminho);
        if resultado < 0 || caminho.is_null() {
            CoTaskMemFree(caminho.cast());
            return Err(io::Error::other("A pasta ProgramData do Windows está indisponível."));
        }
        let tamanho = (0..).take_while(|&i| *caminho.add(i) != 0).count();
        let pasta = OsString::from_wide(std::slice::from_raw_parts(caminho, tamanho));
        CoTaskMemFree(caminho.cast());
        Ok(PathBuf::from(pasta))
    }
}

/// A pasta de dados do servidor. Windows: `ProgramData\Baiacu NFS-e Server` (em desenvolvimento,
/// `BAIACU_SERVIDOR_DADOS` troca a pasta, para testar a ponte sem mexer na instalação do
/// computador). Linux: `BAIACU_DADOS`, ou `/dados`.
pub(super) fn dados() -> io::Result<PathBuf> {
    #[cfg(windows)]
    {
        #[cfg(debug_assertions)]
        if let Some(pasta) = std::env::var_os("BAIACU_SERVIDOR_DADOS").filter(|p| !p.is_empty()) {
            return Ok(PathBuf::from(pasta));
        }
        Ok(program_data()?.join(PASTA_DADOS))
    }
    #[cfg(not(windows))]
    {
        Ok(std::env::var_os("BAIACU_DADOS")
            .filter(|p| !p.is_empty())
            .map_or_else(|| PathBuf::from("/dados"), PathBuf::from))
    }
}

pub(super) fn logs() -> io::Result<PathBuf> {
    Ok(dados()?.join("logs"))
}

/// Logs do painel e da ponte que ele usa, separados dos logs do serviço.
pub(super) fn logs_painel() -> io::Result<PathBuf> {
    Ok(logs()?.join("painel"))
}

fn arquivo() -> io::Result<PathBuf> {
    Ok(dados()?.join("servidor.json"))
}

/// O Painel Servidor: o painel do servidor pelo navegador, servido pelo próprio servidor (HTTPS).
/// O IP e a porta são os da aba WEB, usados também pelo Baiacu Cliente WEB.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub(super) struct PainelWeb {
    #[serde(default)]
    pub(super) ativo: bool,
    /// IP ou domínio de acesso ao painel. Define onde ele escuta (`web::escuta_do_endereco`):
    /// vazio ou localhost, só este computador; um IPv4 deste computador, só ele; outro IPv4 ou
    /// um domínio, todas as redes. A porta é a porta real em que ele escuta.
    #[serde(default)]
    pub(super) endereco: String,
    #[serde(default = "porta_web_padrao")]
    pub(super) porta: u16,
    /// Caminho do painel no endereço (`/` ou `/<nome>/`).
    #[serde(default = "caminho_painel_padrao")]
    pub(super) caminho: String,
}

impl Default for PainelWeb {
    fn default() -> Self {
        Self {
            ativo: false,
            endereco: String::new(),
            porta: PORTA_WEB_PADRAO,
            caminho: CAMINHO_PAINEL_PADRAO.to_owned(),
        }
    }
}

/// O Baiacu no navegador (Baiacu Cliente WEB). Usa o IP e a porta do Painel Servidor: cada
/// navegador entra como mais um computador, pela ponte do motor até a porta dos computadores.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub(super) struct ClienteWeb {
    #[serde(default)]
    pub(super) ativo: bool,
    /// Máximo de conexões: navegadores conectados ao mesmo tempo.
    #[serde(default = "limite_web_padrao")]
    pub(super) limite: u16,
    /// Caminho do Baiacu Cliente WEB no endereço (`/` ou `/<nome>/`).
    #[serde(default = "caminho_baiacu_web_padrao")]
    pub(super) caminho: String,
}

impl Default for ClienteWeb {
    fn default() -> Self {
        Self { ativo: false, limite: LIMITE_WEB_PADRAO, caminho: CAMINHO_BAIACU_WEB_PADRAO.to_owned() }
    }
}

/// Um caminho do endereço: `/` ou um nome só com letras minúsculas, números e hífen entre
/// barras (`/baiacu/`, `/admin/`), de até 32 letras.
pub(super) fn caminho_valido(caminho: &str) -> bool {
    if caminho == "/" {
        return true;
    }
    let Some(nome) = caminho.strip_prefix('/').and_then(|c| c.strip_suffix('/')) else {
        return false;
    };
    (1..=32).contains(&nome.len())
        && !nome.starts_with('-')
        && !nome.ends_with('-')
        && nome.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Acerta o que a pessoa digitou: sem espaços, com as barras do começo e do fim (`baiacu` vira
/// `/baiacu/`). A validação vem depois, em `caminho_valido`.
pub(super) fn normalizar_caminho(caminho: &str) -> String {
    let nome = caminho.trim().trim_matches('/');
    if nome.is_empty() { "/".to_owned() } else { format!("/{nome}/") }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub(super) struct Config {
    /// Pasta que contém a pasta `database`. Vazia enquanto o servidor não foi configurado.
    #[serde(default)]
    pub(super) raiz: Option<PathBuf>,
    #[serde(default = "porta_padrao")]
    pub(super) porta: u16,
    /// Ausente: no Windows, desligado; no Linux, ligado na porta padrão.
    #[serde(default)]
    pub(super) painel_web: Option<PainelWeb>,
    /// Ausente: desligado.
    #[serde(default)]
    pub(super) cliente_web: Option<ClienteWeb>,
    #[cfg(target_os = "linux")]
    #[serde(default)]
    pub(super) conexao_pausada: bool,
}

fn porta_padrao() -> u16 {
    PORTA_PADRAO
}

fn porta_web_padrao() -> u16 {
    PORTA_WEB_PADRAO
}

fn caminho_painel_padrao() -> String {
    CAMINHO_PAINEL_PADRAO.to_owned()
}

fn caminho_baiacu_web_padrao() -> String {
    CAMINHO_BAIACU_WEB_PADRAO.to_owned()
}

fn limite_web_padrao() -> u16 {
    LIMITE_WEB_PADRAO
}

impl Default for Config {
    fn default() -> Self {
        Self {
            raiz: None,
            porta: PORTA_PADRAO,
            painel_web: None,
            cliente_web: None,
            #[cfg(target_os = "linux")]
            conexao_pausada: false,
        }
    }
}

impl Config {
    pub(super) fn ler() -> io::Result<Self> {
        match fs::read(arquivo()?) {
            Ok(dados) => serde_json::from_slice(&dados)
                .map_err(|_| io::Error::other("A configuração do servidor está ilegível.")),
            Err(erro) if erro.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(erro) => Err(erro),
        }
    }

    /// Grava a configuração inteira antes de trocar o arquivo anterior.
    pub(super) fn gravar(&self) -> io::Result<()> {
        let destino = arquivo()?;
        if let Some(pasta) = destino.parent() {
            fs::create_dir_all(pasta)?;
        }
        let temporario = destino.with_extension("tmp");
        let mut saida = File::create(&temporario)?;
        saida.write_all(&serde_json::to_vec_pretty(self)?)?;
        saida.sync_all()?;
        drop(saida);
        fs::rename(temporario, &destino)?;
        #[cfg(unix)]
        File::open(dados()?)?.sync_all()?;
        Ok(())
    }

    /// O Painel Servidor em vigor: o configurado ou, sem configuração, o padrão do sistema.
    pub(super) fn painel_web(&self) -> PainelWeb {
        self.painel_web.clone().unwrap_or_else(|| PainelWeb {
            ativo: cfg!(not(windows)),
            ..PainelWeb::default()
        })
    }

    /// O Baiacu Cliente WEB em vigor: o configurado ou desligado.
    pub(super) fn cliente_web(&self) -> ClienteWeb {
        self.cliente_web.clone().unwrap_or_default()
    }

    /// A porta WEB abre se o Painel Servidor ou o Baiacu Cliente WEB estiver ligado.
    pub(super) fn porta_web_aberta(&self) -> bool {
        self.painel_web().ativo || self.cliente_web().ativo
    }

    /// Liga ou desliga o Baiacu Cliente WEB e define o caminho e o máximo de conexões dele. Ele
    /// usa o IP, a porta e o certificado HTTPS do Painel Servidor (aba WEB).
    pub(super) fn definir_cliente_web(&mut self, ativo: bool, limite: u16, caminho: &str) -> io::Result<()> {
        self.ajustar_cliente_web(ativo, limite, caminho)?;
        self.gravar()
    }

    fn ajustar_cliente_web(&mut self, ativo: bool, limite: u16, caminho: &str) -> io::Result<()> {
        let caminho = normalizar_caminho(caminho);
        if !caminho_valido(&caminho) {
            return Err(io::Error::other(CAMINHO_RECUSADO));
        }
        if caminho == self.painel_web().caminho {
            return Err(io::Error::other(CAMINHOS_IGUAIS));
        }
        if !(1..=LIMITE_WEB_MAXIMO).contains(&limite) {
            return Err(io::Error::other(format!(
                "Informe um máximo de 1 a {LIMITE_WEB_MAXIMO} conexões ao mesmo tempo."
            )));
        }
        if ativo && self.painel_web().porta == self.porta {
            return Err(io::Error::other(PORTA_IGUAL));
        }
        self.cliente_web = Some(ClienteWeb { ativo, limite, caminho });
        Ok(())
    }

    /// Liga ou desliga o Painel Servidor (o painel pelo navegador) e define o IP, a porta HTTPS
    /// e o caminho dele. O IP e a porta valem também para o Baiacu Cliente WEB. Sem caminho, fica
    /// o atual.
    pub(super) fn definir_painel_web(
        &mut self,
        ativo: bool,
        endereco: &str,
        porta: u16,
        caminho: Option<&str>,
    ) -> io::Result<()> {
        self.ajustar_painel_web(ativo, endereco, porta, caminho)?;
        self.gravar()
    }

    fn ajustar_painel_web(&mut self, ativo: bool, endereco: &str, porta: u16, caminho: Option<&str>) -> io::Result<()> {
        if porta == 0 {
            return Err(io::Error::other("Informe uma porta HTTPS entre 1 e 65535."));
        }
        let endereco = endereco.trim();
        let dominio = endereco.strip_suffix('.').unwrap_or(endereco);
        if !endereco.is_empty() && (dominio.len() > 253 || dominio.split('.').any(|parte| {
            parte.is_empty() || parte.len() > 63 || parte.starts_with('-') || parte.ends_with('-')
                || !parte.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })) {
            return Err(io::Error::other(
                "Informe um IPv4 ou domínio para a aba WEB (por exemplo, painel.empresa.com.br).",
            ));
        }
        if (ativo || self.cliente_web().ativo) && porta == self.porta {
            return Err(io::Error::other(PORTA_IGUAL));
        }
        let caminho = match caminho {
            None => self.painel_web().caminho,
            Some(pedido) => {
                let caminho = normalizar_caminho(pedido);
                if !caminho_valido(&caminho) {
                    return Err(io::Error::other(CAMINHO_RECUSADO));
                }
                if caminho == self.cliente_web().caminho {
                    return Err(io::Error::other(CAMINHOS_IGUAIS));
                }
                caminho
            }
        };
        self.painel_web = Some(PainelWeb { ativo, endereco: endereco.to_owned(), porta, caminho });
        Ok(())
    }
}

const CAMINHO_RECUSADO: &str =
    "Use no caminho só letras minúsculas, números e hífen, como /baiacu/ ou /admin/ (ou / para a raiz).";
const CAMINHOS_IGUAIS: &str = "O caminho do Painel Servidor e o do Baiacu Cliente WEB precisam ser diferentes.";
const PORTA_IGUAL: &str = "A porta HTTPS da aba WEB precisa ser diferente da porta dos computadores.";

/// A raiz de um database escolhido: a pasta acima de `database`.
pub(super) fn raiz_do_database(pasta: &Path) -> Option<PathBuf> {
    let nome = pasta.file_name()?.to_str()?;
    nome.eq_ignore_ascii_case("database").then(|| pasta.parent().map(Path::to_path_buf))?
}

pub(super) fn existe_database(raiz: &Path) -> bool {
    raiz.join("database").join("dados.db").is_file()
}

/// Tira o prefixo `\\?\` que `canonicalize` põe no Windows: o firewall não aceita esse formato
/// e ele apareceria no caminho do serviço e no painel.
pub(super) fn caminho_comum(caminho: PathBuf) -> PathBuf {
    match caminho.to_str().and_then(|texto| texto.strip_prefix(r"\\?\")) {
        Some(resto) if resto.as_bytes().get(1) == Some(&b':') => PathBuf::from(resto),
        _ => caminho,
    }
}

/// A pasta com o painel para o navegador (o `flutter build web`): `painel-web` ao lado do
/// executável, ou `BAIACU_PAINEL_WEB`.
pub(super) fn pasta_painel_web() -> Option<PathBuf> {
    pasta_ao_lado("BAIACU_PAINEL_WEB", "painel-web")
}

/// A pasta com o Baiacu para o navegador: `baiacu-web` ao lado do executável, ou `BAIACU_WEB`.
pub(super) fn pasta_baiacu_web() -> Option<PathBuf> {
    pasta_ao_lado("BAIACU_WEB", "baiacu-web")
}

fn pasta_ao_lado(variavel: &str, nome: &str) -> Option<PathBuf> {
    if let Some(pasta) = std::env::var_os(variavel).filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(pasta));
    }
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join(nome))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn caminhos_aceitos_e_recusados() {
        for bom in ["/", "/baiacu/", "/admin/", "/nfse-2026/", "/a/"] {
            assert!(caminho_valido(bom), "{bom}");
        }
        for ruim in ["", "baiacu", "/baiacu", "baiacu/", "/Baiacu/", "/a/b/", "//", "/-x/", "/x-/", "/a b/", "/ação/", "/../"] {
            assert!(!caminho_valido(ruim), "{ruim}");
        }
        assert!(!caminho_valido(&format!("/{}/", "a".repeat(33))));
    }

    #[test]
    fn normalizar_poe_as_barras() {
        assert_eq!(normalizar_caminho(" baiacu "), "/baiacu/");
        assert_eq!(normalizar_caminho("/admin"), "/admin/");
        assert_eq!(normalizar_caminho(""), "/");
        assert_eq!(normalizar_caminho("///"), "/");
    }

    #[test]
    fn configuracao_antiga_ganha_os_padroes() {
        let antiga: Config = serde_json::from_str(r#"{"porta": 8443, "painel_web": {"ativo": true, "porta": 8444}}"#).unwrap();
        assert_eq!(antiga.painel_web().caminho, "/");
        assert_eq!(antiga.cliente_web(), ClienteWeb::default());
        assert!(!antiga.cliente_web().ativo);
        assert!(antiga.porta_web_aberta());
    }

    #[test]
    fn caminhos_do_painel_e_do_baiacu_cliente_web_nunca_iguais() {
        let mut c = Config::default();
        // Linux sem configuração: Painel Servidor ligado em "/", Baiacu Cliente WEB em "/baiacu/".
        assert_eq!(c.ajustar_cliente_web(true, 20, "/").unwrap_err().to_string(), CAMINHOS_IGUAIS);
        c.ajustar_cliente_web(true, 20, "web").unwrap();
        assert_eq!(c.cliente_web().caminho, "/web/");
        assert_eq!(c.ajustar_painel_web(true, "", 8444, Some("/web/")).unwrap_err().to_string(), CAMINHOS_IGUAIS);
        c.ajustar_painel_web(true, "", 8444, Some("admin")).unwrap();
        assert_eq!(c.painel_web().caminho, "/admin/");
        // Sem caminho, o Painel Servidor fica com o atual.
        c.ajustar_painel_web(false, "painel.exemplo.com.br", 9444, None).unwrap();
        let painel = c.painel_web();
        assert_eq!((painel.ativo, painel.endereco.as_str(), painel.porta, painel.caminho.as_str()), (false, "painel.exemplo.com.br", 9444, "/admin/"));
        assert!(c.porta_web_aberta(), "o Baiacu Cliente WEB segue ligado na mesma porta");
    }

    #[test]
    fn limites_e_porta_da_aba_web() {
        let mut c = Config::default();
        assert!(c.ajustar_cliente_web(true, 0, "/baiacu/").is_err());
        assert!(c.ajustar_cliente_web(true, LIMITE_WEB_MAXIMO + 1, "/baiacu/").is_err());
        c.ajustar_cliente_web(true, LIMITE_WEB_MAXIMO, "/baiacu/").unwrap();
        assert_eq!(c.ajustar_painel_web(false, "", PORTA_PADRAO, None).unwrap_err().to_string(), PORTA_IGUAL);
        assert!(c.ajustar_painel_web(true, "", 0, None).is_err());
        assert!(c.ajustar_painel_web(true, "-x.com", 8444, None).is_err());
        // Desligados os dois, a porta pode até coincidir (nada escuta nela).
        c.ajustar_cliente_web(false, 20, "/baiacu/").unwrap();
        c.ajustar_painel_web(false, "", PORTA_PADRAO, None).unwrap();
        assert!(!c.porta_web_aberta());
        assert_eq!(c.ajustar_cliente_web(true, 20, "/baiacu/").unwrap_err().to_string(), PORTA_IGUAL);
    }
}
