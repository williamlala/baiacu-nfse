//! Transferências de arquivos grandes do servidor, por ficha.
//!
//! O arquivo que o servidor gera (exportação, relatório, backup, logs) fica numa pasta própria
//! (`definir_pasta`; no servidor, `<dados>/transferencias`) e quem pediu o busca aos pedaços,
//! lendo do disco: o Modo Cliente pela própria conexão (`transferencia.ler`), o navegador pelo
//! endereço `<caminho>/baixar/<ficha>` da porta WEB (com retomada por `Range`) e o painel do
//! servidor pelos backups e logs. Nada passa inteiro pela memória.
//!
//! A ficha é aleatória (24 bytes), fica presa a quem pediu (a sessão e o computador ou o
//! navegador) e vale por **30 minutos de inatividade** (regra do usuário, 12/12/2026): cada uso
//! recomeça o relógio, com uma transferência em andamento ela nunca vence, e uma queda no meio
//! não perde nada (a ficha e o arquivo continuam, e a transferência retoma de onde parou). O
//! arquivo só sai quando quem pediu termina ou cancela, ou depois de 30 minutos sem uso.
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    erro::{Erro, Res},
    registro,
};

/// Sem nenhum uso por esse tempo, a ficha vence e o arquivo é apagado.
pub const INATIVIDADE: Duration = Duration::from_secs(30 * 60);
/// Maior pedaço lido de uma vez pelo Modo Cliente (o computador pede 4 MiB).
pub const PEDACO_MAXIMO: usize = 8 * 1024 * 1024;
/// Fichas vivas no servidor inteiro e por dono.
const LIMITE_FICHAS: usize = 64;
const LIMITE_POR_DONO: usize = 16;
/// Abaixo disso de espaço livre, o servidor não começa a gerar um arquivo.
pub const ESPACO_MINIMO: u64 = 256 * 1024 * 1024;
/// De quanto em quanto tempo as fichas vencidas saem.
const VARREDURA: Duration = Duration::from_secs(60);
/// Extensão dos arquivos das fichas na pasta (o resto da pasta é de gerações em andamento).
const EXTENSAO: &str = "transferencia";

/// Quem pediu o arquivo: só ele o busca.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dono {
    /// Uma sessão do Modo Cliente ou do Baiacu pelo navegador, no computador (ou navegador) de
    /// onde ela entrou (`dispositivo`, o mesmo do servidor). A retomada depois de uma queda
    /// mantém a sessão.
    Sessao { sessao: u32, dispositivo: String },
    /// O painel do servidor (backup e log): quem tem a ficha, que só sai para quem entrou no
    /// painel.
    Painel,
}

impl Dono {
    fn rotulo(&self) -> String {
        match self {
            Dono::Sessao { sessao, .. } => format!("sessao={sessao}"),
            Dono::Painel => "painel".to_owned(),
        }
    }
}

/// O que a ficha guarda: um arquivo para baixar ou um envio (o backup a restaurar, que chega
/// aos pedaços).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tipo {
    Download,
    Envio,
}

struct Registro {
    caminho: PathBuf,
    nome: String,
    /// Download: o tamanho do arquivo. Envio: quanto já chegou.
    tamanho: u64,
    /// Envio: o tamanho anunciado (0: não informado).
    total: u64,
    dono: Dono,
    tipo: Tipo,
    /// Versão do arquivo para a retomada do navegador (`ETag` / `If-Range`).
    etiqueta: String,
    ultimo_uso: Instant,
    /// Transferências abertas agora (download pelo navegador, envio). Com alguma, não vence.
    em_uso: u32,
    /// Envio: o último pedaço caiu no meio; o próximo que abrir é uma retomada (vai para o log).
    interrompido: bool,
}

/// A ficha de um download, para a tela: a ficha, o nome sugerido e o tamanho.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ficha {
    pub ficha: String,
    pub nome: String,
    pub tamanho: u64,
}

impl Ficha {
    pub fn json(&self) -> Value {
        json!({"ficha": self.ficha, "nome": self.nome, "tamanho": self.tamanho})
    }
}

/// As fichas vivas. Separado do estado global para os testes simularem o relógio.
struct Fichas {
    pasta: PathBuf,
    todas: HashMap<String, Registro>,
}

/// Os 8 primeiros caracteres: bastam para seguir a ficha no log sem expô-la.
fn curta(ficha: &str) -> &str {
    ficha.get(..8).unwrap_or(ficha)
}

fn nova_ficha() -> String {
    hex::encode(crate::chaves::aleatorio(24))
}

fn etiqueta_de(ficha: &str, tamanho: u64) -> String {
    format!("\"{}-{tamanho:x}\"", curta(ficha))
}

impl Fichas {
    fn novo(pasta: PathBuf) -> Self {
        Self { pasta, todas: HashMap::new() }
    }

    fn caminho(&self, ficha: &str) -> PathBuf {
        self.pasta.join(format!("{ficha}.{EXTENSAO}"))
    }

    /// Tira as vencidas (sem uso há [INATIVIDADE] e sem transferência aberta). Devolve os
    /// arquivos a apagar (fora da trava).
    fn varrer(&mut self, agora: Instant) -> Vec<PathBuf> {
        let mut apagar = Vec::new();
        self.todas.retain(|ficha, r| {
            let parado = agora.saturating_duration_since(r.ultimo_uso);
            let fica = r.em_uso > 0 || parado < INATIVIDADE;
            if !fica {
                registro::info(
                    "servidor",
                    &format!(
                        "transferencia=vencida ficha={} {} parada_s={} motivo=inatividade",
                        curta(ficha),
                        r.dono.rotulo(),
                        parado.as_secs()
                    ),
                );
                apagar.push(r.caminho.clone());
            }
            fica
        });
        apagar
    }

    fn conferir_limites(&self, dono: &Dono) -> Res<()> {
        if self.todas.len() >= LIMITE_FICHAS {
            return Err(Erro::novo(
                "ServidorOcupado",
                "Há muitos arquivos aguardando transferência no servidor. Tente de novo em alguns minutos.",
            ));
        }
        if *dono != Dono::Painel && self.todas.values().filter(|r| r.dono == *dono).count() >= LIMITE_POR_DONO {
            return Err(Erro::novo(
                "ServidorOcupado",
                "Há muitos arquivos deste computador aguardando transferência. Termine ou cancele os downloads em andamento.",
            ));
        }
        Ok(())
    }

    /// Registra o arquivo gerado (movido para a pasta, se ainda não estiver nela).
    fn criar(&mut self, arquivo: &Path, nome: &str, dono: Dono, agora: Instant) -> Res<Ficha> {
        self.conferir_limites(&dono)?;
        let ficha = nova_ficha();
        let destino = self.caminho(&ficha);
        fs::create_dir_all(&self.pasta)?;
        // No mesmo disco é só um nome novo; de outro disco, o arquivo é copiado.
        if fs::rename(arquivo, &destino).is_err() {
            fs::copy(arquivo, &destino).inspect_err(|_| {
                let _ = fs::remove_file(&destino);
            })?;
            let _ = fs::remove_file(arquivo);
        }
        let caminho = destino;
        let tamanho = fs::metadata(&caminho)?.len();
        registro::info(
            "servidor",
            &format!(
                "transferencia=criada ficha={} {} nome={} tamanho={tamanho}",
                curta(&ficha),
                dono.rotulo(),
                registro::mascarar(nome)
            ),
        );
        self.todas.insert(
            ficha.clone(),
            Registro {
                caminho,
                nome: nome.to_owned(),
                tamanho,
                total: 0,
                etiqueta: etiqueta_de(&ficha, tamanho),
                dono,
                tipo: Tipo::Download,
                ultimo_uso: agora,
                em_uso: 0,
                interrompido: false,
            },
        );
        Ok(Ficha { ficha, nome: nome.to_owned(), tamanho })
    }

    fn ler(&mut self, ficha: &str, dono: &Dono, inicio: u64, tamanho: usize, agora: Instant) -> Res<(Vec<u8>, u64)> {
        let r = self
            .todas
            .get_mut(ficha)
            .filter(|r| r.dono == *dono && r.tipo == Tipo::Download)
            .ok_or_else(vencida)?;
        r.ultimo_uso = agora;
        if inicio > r.tamanho {
            return Err(Erro::valor("Posição inválida no arquivo do servidor."));
        }
        let quanto = (r.tamanho - inicio).min(tamanho.min(PEDACO_MAXIMO) as u64) as usize;
        let mut arquivo = fs::File::open(&r.caminho).map_err(|_| vencida())?;
        arquivo.seek(SeekFrom::Start(inicio))?;
        let mut dados = vec![0u8; quanto];
        arquivo.read_exact(&mut dados)?;
        if inicio == 0 || inicio + quanto as u64 == r.tamanho {
            registro::info(
                "servidor",
                &format!(
                    "transferencia={} ficha={} {} inicio={inicio} tamanho={}",
                    if inicio == 0 { "leitura_inicio" } else { "leitura_fim" },
                    curta(ficha),
                    r.dono.rotulo(),
                    r.tamanho
                ),
            );
        }
        Ok((dados, r.tamanho))
    }

    /// Quem pediu terminou (ou desistiu): a ficha sai e o arquivo é apagado.
    fn encerrar(&mut self, ficha: &str, dono: &Dono, motivo: &str) -> Option<PathBuf> {
        if !self.todas.get(ficha).is_some_and(|r| r.dono == *dono) {
            return None;
        }
        let r = self.todas.remove(ficha)?;
        registro::info(
            "servidor",
            &format!("transferencia={motivo} ficha={} {} tamanho={}", curta(ficha), r.dono.rotulo(), r.tamanho),
        );
        Some(r.caminho)
    }
}

fn vencida() -> Erro {
    Erro::novo(
        "TransferenciaVencida",
        "O arquivo não está mais disponível no servidor (ficou 30 minutos sem uso ou foi cancelado). Gere o arquivo de novo.",
    )
}

static FICHAS: Mutex<Option<Fichas>> = Mutex::new(None);

fn pasta_padrao() -> PathBuf {
    std::env::temp_dir().join(format!("baiacu-transferencias-{}", std::process::id()))
}

/// Com as fichas (abre o estado na primeira vez, na pasta padrão).
fn com_fichas<T>(f: impl FnOnce(&mut Fichas) -> T) -> T {
    let mut guarda = FICHAS.lock().unwrap_or_else(PoisonError::into_inner);
    let fichas = guarda.get_or_insert_with(|| Fichas::novo(pasta_padrao()));
    f(fichas)
}

fn apagar(arquivos: Vec<PathBuf>) {
    for arquivo in arquivos {
        match fs::remove_file(&arquivo) {
            Ok(()) => registro::info("servidor", "transferencia=arquivo_apagado"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => registro::aviso("servidor", &format!("transferencia=arquivo_nao_apagado erro={e}")),
        }
    }
}

/// Liga a varredura das fichas vencidas (uma linha de execução, a cada minuto).
fn iniciar_varredura() {
    static INICIADA: OnceLock<()> = OnceLock::new();
    INICIADA.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("baiacu-transferencias".into())
            .spawn(|| loop {
                std::thread::sleep(VARREDURA);
                apagar(com_fichas(|f| f.varrer(Instant::now())));
            });
    });
}

/// A pasta das transferências (no servidor, `<dados>/transferencias`). Na primeira vez em cada
/// execução, o que sobrou nela de uma execução anterior é apagado: as fichas ficam só na
/// memória, e ninguém mais busca aqueles arquivos.
pub fn definir_pasta(pasta: PathBuf) {
    static LIMPA: OnceLock<()> = OnceLock::new();
    if let Err(e) = fs::create_dir_all(&pasta) {
        registro::erro("servidor", &format!("transferencia=pasta_indisponivel erro={e}"));
    }
    LIMPA.get_or_init(|| {
        let mut apagados = 0;
        for entrada in fs::read_dir(&pasta).into_iter().flatten().flatten() {
            let caminho = entrada.path();
            let ok = if caminho.is_dir() { fs::remove_dir_all(&caminho) } else { fs::remove_file(&caminho) };
            apagados += usize::from(ok.is_ok());
        }
        if apagados > 0 {
            registro::info("servidor", &format!("transferencia=sobras_apagadas quantidade={apagados}"));
        }
    });
    com_fichas(|f| f.pasta = pasta);
    iniciar_varredura();
}

/// A pasta onde os arquivos das transferências são gerados e guardados.
pub fn pasta() -> PathBuf {
    let pasta = com_fichas(|f| f.pasta.clone());
    let _ = fs::create_dir_all(&pasta);
    pasta
}

/// Espaço livre no disco de `caminho` (nulo se não deu para saber).
pub fn espaco_livre(caminho: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let largo: Vec<u16> = caminho.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut livre = 0u64;
        // SAFETY: caminho terminado em NUL; os ponteiros de saída nulos são aceitos pela API.
        let ok = unsafe { GetDiskFreeSpaceExW(largo.as_ptr(), &mut livre, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(livre)
    }
    #[cfg(target_os = "linux")]
    {
        rustix::fs::statvfs(caminho).ok().map(|s| s.f_bavail.saturating_mul(s.f_frsize))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = caminho;
        None
    }
}

fn megas(bytes: u64) -> String {
    format!("{} MB", bytes / (1024 * 1024))
}

/// Erro de falta de espaço, se for o caso (o disco da pasta das transferências).
pub fn sem_espaco() -> Option<Erro> {
    let livre = espaco_livre(&pasta())?;
    (livre < ESPACO_MINIMO).then(|| {
        registro::aviso("servidor", &format!("transferencia=sem_espaco livre={livre}"));
        Erro::novo(
            "SemEspaco",
            format!(
                "O servidor está sem espaço em disco para gerar o arquivo (livres: {}). Avise o administrador do servidor.",
                megas(livre)
            ),
        )
    })
}

/// Confere o espaço antes de gerar um arquivo.
pub fn conferir_espaco() -> Res<()> {
    sem_espaco().map_or(Ok(()), Err)
}

/// Registra o arquivo gerado para `dono` buscar e devolve a ficha.
pub fn criar(arquivo: &Path, nome: &str, dono: Dono) -> Res<Ficha> {
    let (resultado, vencidas) = com_fichas(|f| {
        let vencidas = f.varrer(Instant::now());
        (f.criar(arquivo, nome, dono, Instant::now()), vencidas)
    });
    apagar(vencidas);
    resultado
}

/// Um pedaço do arquivo (Modo Cliente): até `tamanho` bytes a partir de `inicio`, e o tamanho
/// do arquivo inteiro.
pub fn ler(ficha: &str, dono: &Dono, inicio: u64, tamanho: usize) -> Res<(Vec<u8>, u64)> {
    com_fichas(|f| f.ler(ficha, dono, inicio, tamanho, Instant::now()))
}

/// Quem pediu terminou (`concluida`) ou desistiu (`cancelada`): o arquivo sai.
pub fn encerrar(ficha: &str, dono: &Dono, motivo: &str) -> bool {
    let caminho = com_fichas(|f| f.encerrar(ficha, dono, motivo));
    let achou = caminho.is_some();
    apagar(caminho.into_iter().collect());
    achou
}

/// A ficha de um download de `dono` (para a tela), e recomeça o relógio.
pub fn descrever(ficha: &str, dono: &Dono) -> Res<Ficha> {
    com_fichas(|f| {
        let r = f.todas.get_mut(ficha).filter(|r| r.dono == *dono && r.tipo == Tipo::Download).ok_or_else(vencida)?;
        r.ultimo_uso = Instant::now();
        Ok(Ficha { ficha: ficha.to_owned(), nome: r.nome.clone(), tamanho: r.tamanho })
    })
}

/// Tira a ficha de `dono` e devolve o arquivo dela, que passa a ser de quem chamou (para
/// juntar a outro).
pub fn tirar(ficha: &str, dono: &Dono) -> Res<PathBuf> {
    com_fichas(|f| {
        if !f.todas.get(ficha).is_some_and(|r| r.dono == *dono && r.tipo == Tipo::Download && r.em_uso == 0) {
            return Err(vencida());
        }
        f.encerrar(ficha, dono, "juntada").ok_or_else(vencida)
    })
}

/// A sessão saiu do servidor: os arquivos dela saem também (um download aberto pelo navegador
/// termina de ler o que já abriu).
pub fn esquecer_sessao(sessao: u32) {
    let caminhos = com_fichas(|f| {
        let fichas: Vec<String> = f
            .todas
            .iter()
            .filter(|(_, r)| matches!(&r.dono, Dono::Sessao { sessao: s, .. } if *s == sessao))
            .map(|(ficha, _)| ficha.clone())
            .collect();
        fichas
            .iter()
            .filter_map(|ficha| {
                let dono = f.todas.get(ficha)?.dono.clone();
                f.encerrar(ficha, &dono, "encerrada_saida")
            })
            .collect::<Vec<_>>()
    });
    apagar(caminhos);
}

/// Um download aberto (o navegador ou o painel baixando pela porta WEB). Enquanto existir, a
/// ficha não vence; [Uso::tocar] recomeça o relógio da inatividade durante a cópia.
pub struct Uso {
    pub ficha: String,
    pub caminho: PathBuf,
    pub nome: String,
    pub tamanho: u64,
    pub etiqueta: String,
}

impl Uso {
    pub fn tocar(&self) {
        com_fichas(|f| {
            if let Some(r) = f.todas.get_mut(&self.ficha) {
                r.ultimo_uso = Instant::now();
            }
        });
    }
}

impl Drop for Uso {
    fn drop(&mut self) {
        com_fichas(|f| {
            if let Some(r) = f.todas.get_mut(&self.ficha) {
                r.em_uso = r.em_uso.saturating_sub(1);
                r.ultimo_uso = Instant::now();
            }
        });
    }
}

/// Abre o download da ficha para quem `pode` (o navegador do cookie, o painel).
pub fn abrir(ficha: &str, pode: impl FnOnce(&Dono) -> bool) -> Option<Uso> {
    com_fichas(|f| {
        let r = f.todas.get_mut(ficha).filter(|r| r.tipo == Tipo::Download)?;
        if !pode(&r.dono) {
            return None;
        }
        r.em_uso += 1;
        r.ultimo_uso = Instant::now();
        Some(Uso {
            ficha: ficha.to_owned(),
            caminho: r.caminho.clone(),
            nome: r.nome.clone(),
            tamanho: r.tamanho,
            etiqueta: r.etiqueta.clone(),
        })
    })
}

/// Anexa `arquivo` (que é apagado) ao .zip da ficha, como `nome` dentro dele: o Baiacu pelo
/// navegador junta os relatórios ao .zip das notas no servidor. Devolve a ficha atualizada.
pub fn anexar_ao_zip(ficha: &str, dono: &Dono, arquivo: &Path, nome: &str) -> Res<Ficha> {
    let (caminho, nome_zip) = com_fichas(|f| {
        let r = f
            .todas
            .get_mut(ficha)
            .filter(|r| r.dono == *dono && r.tipo == Tipo::Download && r.em_uso == 0)
            .ok_or_else(vencida)?;
        r.ultimo_uso = Instant::now();
        // Enquanto o .zip cresce, ninguém o abre: conta como uso.
        r.em_uso += 1;
        Ok::<_, Erro>((r.caminho.clone(), r.nome.clone()))
    })?;
    let resultado = crate::exportacao::zip_anexar_no_lugar(&caminho, arquivo, nome);
    let _ = fs::remove_file(arquivo);
    com_fichas(|f| {
        let r = f.todas.get_mut(ficha).ok_or_else(vencida)?;
        r.em_uso = r.em_uso.saturating_sub(1);
        r.ultimo_uso = Instant::now();
        resultado?;
        r.tamanho = fs::metadata(&r.caminho)?.len();
        r.etiqueta = etiqueta_de(ficha, r.tamanho);
        registro::info(
            "servidor",
            &format!(
                "transferencia=anexo ficha={} {} nome={} tamanho={}",
                curta(ficha),
                r.dono.rotulo(),
                registro::mascarar(nome),
                r.tamanho
            ),
        );
        Ok(Ficha { ficha: ficha.to_owned(), nome: nome_zip, tamanho: r.tamanho })
    })
}

// ------------------------------------------------------------------------------------------- //
// Envio (painel: o backup a restaurar chega aos pedaços)
// ------------------------------------------------------------------------------------------- //

/// Uma ficha para receber um arquivo de `total` bytes (0: não informado).
pub fn criar_envio(total: u64) -> Res<String> {
    criar_envio_de(total, Dono::Painel)
}

/// Uma ficha para `dono` enviar um arquivo de `total` bytes aos pedaços. O Baiacu pelo navegador
/// e o Modo Cliente mandam assim, pela própria conexão, o certificado, a planilha ou um pedido
/// grande (um lote importado): uma mensagem só tem teto, o arquivo não (só o espaço em disco).
pub fn criar_envio_de(total: u64, dono: Dono) -> Res<String> {
    let (resultado, vencidas) = com_fichas(|f| {
        let vencidas = f.varrer(Instant::now());
        let resultado = (|| {
            f.conferir_limites(&dono)?;
            fs::create_dir_all(&f.pasta)?;
            let ficha = nova_ficha();
            let caminho = f.caminho(&ficha);
            fs::File::create(&caminho)?;
            registro::info("servidor", &format!("transferencia=envio_criado ficha={} total={total}", curta(&ficha)));
            f.todas.insert(
                ficha.clone(),
                Registro {
                    caminho,
                    nome: String::new(),
                    tamanho: 0,
                    total,
                    etiqueta: String::new(),
                    dono,
                    tipo: Tipo::Envio,
                    ultimo_uso: Instant::now(),
                    em_uso: 0,
                    interrompido: false,
                },
            );
            Ok(ficha)
        })();
        (resultado, vencidas)
    });
    apagar(vencidas);
    resultado
}

/// Grava o pedaço do envio de `dono` que começa em `inicio` e devolve (recebido, total). Fora de
/// ordem (depois de uma queda), o erro `EnvioFora` diz o que já chegou, para continuar dali.
pub fn gravar_envio(ficha: &str, dono: &Dono, inicio: u64, dados: &[u8]) -> Res<(u64, u64)> {
    let total = com_fichas(|f| {
        f.todas.get(ficha).filter(|r| r.tipo == Tipo::Envio && r.dono == *dono).map(|r| r.total)
    })
    .ok_or_else(vencida)?;
    if total > 0 && inicio.saturating_add(dados.len() as u64) > total {
        return Err(Erro::valor("O arquivo enviado passou do tamanho anunciado."));
    }
    if let Some(e) = sem_espaco() {
        return Err(e);
    }
    let mut uso = match abrir_envio(ficha, inicio) {
        Ok(uso) => uso,
        Err(Some(recebido)) => {
            return Err(Erro::novo("EnvioFora", "O envio do arquivo continua de onde parou.")
                .com_dados(json!({"recebido": recebido})));
        }
        Err(None) => return Err(vencida()),
    };
    uso.gravar(dados)?;
    uso.concluir()?;
    drop(uso);
    Ok(situacao_envio(ficha).unwrap_or((inicio + dados.len() as u64, total)))
}

/// O envio de `dono`, completo: a ficha sai e o arquivo passa a ser de quem chamou.
pub fn tirar_envio(ficha: &str, dono: &Dono) -> Res<PathBuf> {
    com_fichas(|f| {
        let r = f
            .todas
            .get(ficha)
            .filter(|r| r.tipo == Tipo::Envio && r.dono == *dono && r.em_uso == 0)
            .ok_or_else(vencida)?;
        if r.total > 0 && r.tamanho != r.total {
            return Err(Erro::valor("O arquivo não chegou inteiro ao servidor. Envie de novo."));
        }
        let r = f.todas.remove(ficha).ok_or_else(vencida)?;
        registro::info("servidor", &format!("transferencia=envio_usado ficha={} tamanho={}", curta(ficha), r.tamanho));
        Ok(r.caminho)
    })
}

/// Quanto do envio já chegou (e o total anunciado); recomeça o relógio.
pub fn situacao_envio(ficha: &str) -> Option<(u64, u64)> {
    com_fichas(|f| {
        let r = f.todas.get_mut(ficha).filter(|r| r.tipo == Tipo::Envio)?;
        r.ultimo_uso = Instant::now();
        Some((r.tamanho, r.total))
    })
}

/// Um envio aberto: grava a partir do que já chegou.
pub struct UsoEnvio {
    ficha: String,
    arquivo: fs::File,
    /// O pedaço chegou inteiro ([UsoEnvio::concluir]); sem isso, o próximo é uma retomada.
    concluido: bool,
}

/// Abre o envio para continuar em `inicio`. Se `inicio` não for o que já chegou, devolve o
/// que já chegou (para o painel continuar dali). Um envio já aberto por outra conexão também
/// devolve o que chegou.
pub fn abrir_envio(ficha: &str, inicio: u64) -> Result<UsoEnvio, Option<u64>> {
    com_fichas(|f| {
        let r = f.todas.get_mut(ficha).filter(|r| r.tipo == Tipo::Envio).ok_or(None)?;
        r.ultimo_uso = Instant::now();
        if inicio != r.tamanho || r.em_uso > 0 {
            return Err(Some(r.tamanho));
        }
        let mut arquivo = fs::OpenOptions::new().write(true).open(&r.caminho).map_err(|_| None)?;
        // O que passou do último pedaço confirmado (gravado antes de uma queda) sai.
        arquivo.set_len(r.tamanho).map_err(|_| Some(r.tamanho))?;
        arquivo.seek(SeekFrom::Start(r.tamanho)).map_err(|_| Some(r.tamanho))?;
        r.em_uso += 1;
        if std::mem::take(&mut r.interrompido) {
            registro::info(
                "servidor",
                &format!("transferencia=envio_retomado ficha={} inicio={} total={}", curta(ficha), r.tamanho, r.total),
            );
        }
        Ok(UsoEnvio { ficha: ficha.to_owned(), arquivo, concluido: false })
    })
}

impl UsoEnvio {
    /// Grava e conta o pedaço (só o que chegou inteiro na gravação conta).
    pub fn gravar(&mut self, dados: &[u8]) -> std::io::Result<()> {
        self.arquivo.write_all(dados)?;
        com_fichas(|f| {
            if let Some(r) = f.todas.get_mut(&self.ficha) {
                r.tamanho += dados.len() as u64;
                r.ultimo_uso = Instant::now();
            }
        });
        Ok(())
    }

    /// O pedaço terminou: grava no disco de verdade. O último (chegou o total anunciado) vai
    /// para o log.
    pub fn concluir(&mut self) -> std::io::Result<()> {
        self.arquivo.sync_all()?;
        self.concluido = true;
        com_fichas(|f| {
            if let Some(r) = f.todas.get(&self.ficha).filter(|r| r.total > 0 && r.tamanho == r.total) {
                registro::info(
                    "servidor",
                    &format!("transferencia=envio_completo ficha={} tamanho={}", curta(&self.ficha), r.tamanho),
                );
            }
        });
        Ok(())
    }
}

impl Drop for UsoEnvio {
    fn drop(&mut self) {
        com_fichas(|f| {
            if let Some(r) = f.todas.get_mut(&self.ficha) {
                r.em_uso = r.em_uso.saturating_sub(1);
                r.ultimo_uso = Instant::now();
                r.interrompido |= !self.concluido;
            }
        });
    }
}

/// O envio completo, para restaurar. Ele só sai do servidor quando a restauração dá certo
/// ([EnvioPronto::concluir]): se ela falhar (senha mestra errada, a conexão do painel caiu no
/// fim do envio), o mesmo arquivo serve para tentar de novo, sem enviar tudo outra vez, até
/// ficar 30 minutos sem uso. Incompleto (menor que o total anunciado), com o envio aberto ou
/// já em restauração: nulo.
pub fn envio_pronto(ficha: &str) -> Option<EnvioPronto> {
    com_fichas(|f| {
        let r = f.todas.get_mut(ficha).filter(|r| r.tipo == Tipo::Envio && r.em_uso == 0)?;
        if r.tamanho == 0 || (r.total > 0 && r.tamanho != r.total) {
            return None;
        }
        r.em_uso += 1;
        r.ultimo_uso = Instant::now();
        registro::info("servidor", &format!("transferencia=envio_recebido ficha={} tamanho={}", curta(ficha), r.tamanho));
        Some(EnvioPronto { ficha: ficha.to_owned(), caminho: r.caminho.clone() })
    })
}

/// O backup enviado, separado para a restauração. Enquanto existir, a ficha não vence.
pub struct EnvioPronto {
    ficha: String,
    pub caminho: PathBuf,
}

impl EnvioPronto {
    /// A restauração deu certo: o arquivo sai do servidor.
    pub fn concluir(self) {
        let caminho = com_fichas(|f| f.todas.remove(&self.ficha).map(|r| r.caminho));
        if caminho.is_some() {
            registro::info("servidor", &format!("transferencia=envio_restaurado ficha={}", curta(&self.ficha)));
        }
        apagar(caminho.into_iter().collect());
    }
}

impl Drop for EnvioPronto {
    fn drop(&mut self) {
        com_fichas(|f| {
            if let Some(r) = f.todas.get_mut(&self.ficha) {
                r.em_uso = r.em_uso.saturating_sub(1);
                r.ultimo_uso = Instant::now();
            }
        });
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn sessao(n: u32) -> Dono {
        Dono::Sessao { sessao: n, dispositivo: "pc1".into() }
    }

    fn arquivo(pasta: &Path, nome: &str, tamanho: usize) -> PathBuf {
        let caminho = pasta.join(nome);
        fs::write(&caminho, (0..tamanho).map(|i| (i % 251) as u8).collect::<Vec<_>>()).unwrap();
        caminho
    }

    /// Envio aos pedaços pela conexão (navegador e Modo Cliente): só o dono grava e tira, fora
    /// de ordem diz o que chegou, incompleto não sai, e o arquivo volta inteiro.
    #[test]
    fn envio_da_sessao_aos_pedacos() {
        let pasta = tempfile::tempdir().unwrap();
        com_fichas(|f| {
            if f.pasta.as_os_str().is_empty() {
                f.pasta = pasta.path().to_path_buf();
            }
        });
        let ficha = criar_envio_de(10, sessao(71)).unwrap();
        assert_eq!(gravar_envio(&ficha, &sessao(71), 0, b"abcd").unwrap(), (4, 10));
        // Outra sessão não grava nem tira.
        assert!(gravar_envio(&ficha, &sessao(72), 4, b"efgh").is_err());
        assert!(tirar_envio(&ficha, &sessao(72)).is_err());
        // Pedaço repetido (depois de uma queda): o erro diz o que já chegou.
        let e = gravar_envio(&ficha, &sessao(71), 0, b"abcd").unwrap_err();
        assert_eq!(e.tipo, "EnvioFora");
        // Incompleto não sai; passar do anunciado é recusado.
        assert!(tirar_envio(&ficha, &sessao(71)).is_err());
        assert!(gravar_envio(&ficha, &sessao(71), 4, b"efghijk").is_err());
        assert_eq!(gravar_envio(&ficha, &sessao(71), 4, b"efghij").unwrap(), (10, 10));
        let caminho = tirar_envio(&ficha, &sessao(71)).unwrap();
        assert_eq!(fs::read(&caminho).unwrap(), b"abcdefghij");
        let _ = fs::remove_file(caminho);
        // A ficha saiu: tirar de novo falha.
        assert!(tirar_envio(&ficha, &sessao(71)).is_err());
    }

    #[test]
    fn vence_so_depois_de_30_minutos_sem_uso() {
        let pasta = tempfile::tempdir().unwrap();
        let mut f = Fichas::novo(pasta.path().join("t"));
        let t0 = Instant::now();
        let ficha = f.criar(&arquivo(pasta.path(), "a.zip", 1000), "a.zip", sessao(1), t0).unwrap();
        // 29 min parada: continua.
        assert!(f.varrer(t0 + Duration::from_secs(29 * 60)).is_empty());
        // Um uso aos 29 min recomeça o relógio: aos 58 min (29 sem uso) continua.
        f.ler(&ficha.ficha, &sessao(1), 0, 10, t0 + Duration::from_secs(29 * 60)).unwrap();
        assert!(f.varrer(t0 + Duration::from_secs(58 * 60)).is_empty());
        // 30 min depois do último uso: vence e o arquivo sai.
        let apagar = f.varrer(t0 + Duration::from_secs(59 * 60));
        assert_eq!(apagar.len(), 1);
        assert!(f.ler(&ficha.ficha, &sessao(1), 0, 10, t0 + Duration::from_secs(59 * 60)).is_err());
    }

    #[test]
    fn com_transferencia_aberta_nunca_vence() {
        let pasta = tempfile::tempdir().unwrap();
        let mut f = Fichas::novo(pasta.path().join("t"));
        let t0 = Instant::now();
        let ficha = f.criar(&arquivo(pasta.path(), "b.zip", 10), "b.zip", Dono::Painel, t0).unwrap();
        f.todas.get_mut(&ficha.ficha).unwrap().em_uso = 1;
        assert!(f.varrer(t0 + Duration::from_secs(5 * 60 * 60)).is_empty());
        f.todas.get_mut(&ficha.ficha).unwrap().em_uso = 0;
        assert_eq!(f.varrer(t0 + Duration::from_secs(5 * 60 * 60)).len(), 1);
    }

    #[test]
    fn le_aos_pedacos_e_retoma_de_qualquer_ponto() {
        let pasta = tempfile::tempdir().unwrap();
        let mut f = Fichas::novo(pasta.path().join("t"));
        let original = arquivo(pasta.path(), "c.bin", 10_000);
        let esperado: Vec<u8> = (0..10_000).map(|i| (i % 251) as u8).collect();
        let agora = Instant::now();
        let ficha = f.criar(&original, "c.bin", sessao(7), agora).unwrap();
        assert_eq!(ficha.tamanho, 10_000);
        assert!(!original.exists(), "o arquivo vai para a pasta das transferências");
        let mut lido = Vec::new();
        while (lido.len() as u64) < ficha.tamanho {
            let (pedaco, total) = f.ler(&ficha.ficha, &sessao(7), lido.len() as u64, 3000, agora).unwrap();
            assert_eq!(total, 10_000);
            lido.extend(pedaco);
            // "queda" no meio: a mesma posição é lida de novo, igual.
            if lido.len() == 6000 {
                let (de_novo, _) = f.ler(&ficha.ficha, &sessao(7), 3000, 3000, agora).unwrap();
                assert_eq!(de_novo, esperado[3000..6000]);
            }
        }
        assert_eq!(lido, esperado);
        // No fim: pedaço vazio.
        assert!(f.ler(&ficha.ficha, &sessao(7), 10_000, 3000, agora).unwrap().0.is_empty());
        assert!(f.ler(&ficha.ficha, &sessao(7), 10_001, 3000, agora).is_err());
    }

    #[test]
    fn outra_sessao_ou_outro_computador_nao_le() {
        let pasta = tempfile::tempdir().unwrap();
        let mut f = Fichas::novo(pasta.path().join("t"));
        let agora = Instant::now();
        let ficha = f.criar(&arquivo(pasta.path(), "d.zip", 100), "d.zip", sessao(1), agora).unwrap();
        assert!(f.ler(&ficha.ficha, &sessao(2), 0, 10, agora).is_err());
        let outro_pc = Dono::Sessao { sessao: 1, dispositivo: "pc2".into() };
        assert!(f.ler(&ficha.ficha, &outro_pc, 0, 10, agora).is_err());
        assert!(f.ler(&ficha.ficha, &Dono::Painel, 0, 10, agora).is_err());
        assert!(f.encerrar(&ficha.ficha, &sessao(2), "cancelada").is_none());
        let caminho = f.encerrar(&ficha.ficha, &sessao(1), "concluida").unwrap();
        assert!(caminho.is_file());
        assert!(f.ler(&ficha.ficha, &sessao(1), 0, 10, agora).is_err());
    }

    #[test]
    fn limite_de_fichas_por_dono() {
        let pasta = tempfile::tempdir().unwrap();
        let mut f = Fichas::novo(pasta.path().join("t"));
        let agora = Instant::now();
        for i in 0..LIMITE_POR_DONO {
            f.criar(&arquivo(pasta.path(), &format!("{i}.zip"), 1), "x.zip", sessao(1), agora).unwrap();
        }
        let erro = f.criar(&arquivo(pasta.path(), "mais.zip", 1), "x.zip", sessao(1), agora).unwrap_err();
        assert_eq!(erro.tipo, "ServidorOcupado");
        f.criar(&arquivo(pasta.path(), "outro.zip", 1), "x.zip", sessao(2), agora).unwrap();
    }

    #[test]
    fn etiqueta_muda_com_o_tamanho() {
        assert_ne!(etiqueta_de("abcdef0123", 10), etiqueta_de("abcdef0123", 11));
        assert_eq!(curta("abcdef0123"), "abcdef01");
    }

    /// Um pedaço que caiu no meio marca o envio; o próximo que abrir é a retomada (vai para o
    /// log como `envio_retomado`) e desmarca. Pedaço que chega inteiro não marca.
    #[test]
    fn envio_interrompido_marca_a_retomada() {
        let ficha = criar_envio(6).unwrap();
        let interrompido = || com_fichas(|f| f.todas[&ficha].interrompido);
        {
            let mut uso = abrir_envio(&ficha, 0).ok().unwrap();
            uso.gravar(b"ab").unwrap();
            uso.concluir().unwrap();
        }
        assert!(!interrompido());
        {
            let mut uso = abrir_envio(&ficha, 2).ok().unwrap();
            uso.gravar(b"c").unwrap();
            // caiu antes do fim do pedaço
        }
        assert!(interrompido());
        {
            let mut uso = abrir_envio(&ficha, 3).ok().unwrap();
            assert!(!interrompido());
            uso.gravar(b"def").unwrap();
            uso.concluir().unwrap();
        }
        assert!(!interrompido());
        assert_eq!(situacao_envio(&ficha), Some((6, 6)));
        envio_pronto(&ficha).unwrap().concluir();
    }

    /// O espaço livre vem do sistema (GetDiskFreeSpaceExW no Windows, statvfs no Linux): uma
    /// pasta que existe tem algum; uma que não existe não responde (e não trava a geração).
    #[test]
    fn espaco_livre_do_disco() {
        let pasta = tempfile::tempdir().unwrap();
        let livre = espaco_livre(pasta.path()).expect("espaço livre da pasta temporária");
        assert!(livre > 0);
        assert_eq!(espaco_livre(&pasta.path().join("nao-existe").join("nem-esta")), None);
    }
}
