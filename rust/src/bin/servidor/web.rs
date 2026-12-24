//! Painel web: o mesmo painel do servidor, aberto no navegador, servido pelo próprio motor.
//!
//! - HTTPS na porta do painel web (o certificado do servidor ou o do domínio, ver
//!   `Acesso::tls_web`), com os arquivos do painel (`painel-web`, o `flutter build web`).
//! - `/ws`: WebSocket com o mesmo protocolo da ponte do painel local (`{"id": n, "acao": ...}`
//!   e as respostas `{"id": n, "ok": ...}` ou `{"id": n, "erro": "...", "tipo": "..."}`). Cada
//!   conexão tem o próprio login.
//! - `/baixar/<ficha>` entrega um backup ou um log pedido no painel; `/enviar/<ficha>` recebe,
//!   aos pedaços, o backup a restaurar. No caminho do Baiacu Web, `/baixar/<ficha>` entrega o
//!   arquivo que o navegador pediu (exportação, relatório, backup), conferindo o cookie dele.
//!   As fichas são do núcleo (`nucleo::servidor_transferencias`): valem por 30 minutos de
//!   inatividade e o download retoma de onde parou (`Range`).
//!
//! Sem database configurado, criar ou escolher o database pede o código de instalação, que só
//! aparece no log do servidor (no contêiner, `docker logs`): quem abre o endereço não vira MASTER
//! só por chegar primeiro.
use std::{
    collections::HashMap,
    error::Error,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use openssl::ssl::{Ssl, SslAcceptor};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_openssl::SslStream;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        protocol::{Role, WebSocketConfig},
    },
};

use nucleo::servidor_transferencias::{self as transferencias, Dono};

use super::{
    config::{self, ClienteWeb, Config, PainelWeb},
    database,
    motor::{self, Motor},
};

type Canal = SslStream<TcpStream>;
type Resultado = Result<Value, Box<dyn Error + Send + Sync>>;

const LIMITE_CABECALHO: usize = 16 * 1024;
pub(super) const LIMITE_MENSAGEM: usize = 2 * 1024 * 1024;
/// Maior resposta que a ponte do Baiacu Web aceita do servidor: um arquivo de até 32 MB em
/// base64, com folga; é o teto de escrita do próprio servidor. Desde a 1.1.1.2 os arquivos
/// gerados (exportações, relatórios, PDFs) vêm por ficha em `/baixar/<ficha>`, sem passar por
/// aqui; o teto fica para a DANFSe e respostas grandes de consulta. Cada mensagem do navegador
/// continua limitada a [LIMITE_MENSAGEM]; um arquivo ou pedido maior (certificado, planilha,
/// lote) sobe aos pedaços pela mesma conexão (`transferencia.enviar`), sem teto de tamanho.
const LIMITE_RESPOSTA: usize = 48 * 1024 * 1024;
/// Maior backup aceito no envio.
const LIMITE_ENVIO: u64 = 8 * 1024 * 1024 * 1024;
const PRAZO_HANDSHAKE: Duration = Duration::from_secs(10);
const PRAZO_OCIOSO: Duration = Duration::from_secs(60);
const LIMITE_CONEXOES: usize = 64;
/// Bloco da cópia de um download: lido do disco e gravado na conexão, sem juntar o arquivo.
const BLOCO_DOWNLOAD: usize = 256 * 1024;

/// Erro com o tipo que o painel usa para decidir o que fazer (pedir a senha de nível 4 de novo,
/// voltar ao login).
#[derive(Debug)]
struct ErroTipado {
    tipo: String,
    mensagem: String,
}

impl std::fmt::Display for ErroTipado {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.mensagem)
    }
}

impl Error for ErroTipado {}

fn tipado(tipo: &str, mensagem: impl Into<String>) -> Box<dyn Error + Send + Sync> {
    Box::new(ErroTipado { tipo: tipo.to_owned(), mensagem: mensagem.into() })
}

fn erro(mensagem: impl Into<String>) -> Box<dyn Error + Send + Sync> {
    Box::new(io::Error::other(mensagem.into()))
}

// ------------------------------------------------------------------------------------------- //
// Fichas do painel, código de instalação e tentativas de login
// ------------------------------------------------------------------------------------------- //

/// Uma ficha do painel para baixar o arquivo (backup ou log) que já está em `caminho`.
fn nova_ficha(caminho: &Path, nome: &str) -> Result<String, Box<dyn Error + Send + Sync>> {
    let ficha = transferencias::criar(caminho, nome, Dono::Painel).inspect_err(|_| {
        let _ = std::fs::remove_file(caminho);
    })?;
    Ok(ficha.ficha)
}

/// Código da primeira configuração. Vale na execução atual e aparece na saída do processo.
pub(super) fn codigo_instalacao() -> Option<&'static str> {
    static CODIGO: OnceLock<Option<String>> = OnceLock::new();
    CODIGO.get_or_init(|| {
        let mut bytes = [0u8; 24];
        openssl::rand::rand_bytes(&mut bytes).ok()?;
        Some(hex::encode(bytes))
    }).as_deref()
}

fn instalacao_confere(informado: &str) -> bool {
    codigo_instalacao().is_some_and(|esperado| {
        informado.len() == esperado.len() && openssl::memcmp::eq(informado.as_bytes(), esperado.as_bytes())
    })
}

/// Logins recusados por endereço: depois de 5, o endereço espera um minuto.
fn tentativas() -> &'static Mutex<HashMap<IpAddr, (u32, Instant)>> {
    static TENTATIVAS: OnceLock<Mutex<HashMap<IpAddr, (u32, Instant)>>> = OnceLock::new();
    TENTATIVAS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn conferir_tentativas(ip: IpAddr) -> Result<(), Box<dyn Error + Send + Sync>> {
    let mut todas = tentativas().lock().unwrap_or_else(PoisonError::into_inner);
    todas.retain(|_, (_, quando)| quando.elapsed() < Duration::from_secs(60));
    if todas.get(&ip).is_some_and(|(falhas, _)| *falhas >= 5) {
        return Err(erro("Muitas tentativas recusadas. Aguarde um minuto e tente de novo."));
    }
    Ok(())
}

fn anotar_tentativa(ip: IpAddr, aceita: bool) {
    let mut todas = tentativas().lock().unwrap_or_else(PoisonError::into_inner);
    if aceita {
        todas.remove(&ip);
    } else {
        let item = todas.entry(ip).or_insert((0, Instant::now()));
        item.0 += 1;
        item.1 = Instant::now();
    }
}

// ------------------------------------------------------------------------------------------- //
// HTTPS
// ------------------------------------------------------------------------------------------- //

/// O que o painel web está fazendo de verdade: onde escuta ou por que não conseguiu. O painel
/// local, o navegador e o terminal mostram isto, não só o que está configurado.
static ESCUTA: Mutex<Option<Result<(SocketAddr, &'static str), String>>> = Mutex::new(None);

pub(super) fn anotar_escuta(situacao: Option<Result<(SocketAddr, &'static str), String>>) {
    *ESCUTA.lock().unwrap_or_else(PoisonError::into_inner) = situacao;
}

/// A situação real do painel web, para o `estado` dos painéis.
pub(super) fn escuta_atual() -> Value {
    match &*ESCUTA.lock().unwrap_or_else(PoisonError::into_inner) {
        None => Value::Null,
        Some(Ok((endereco, alcance))) => json!({"endereco": endereco.to_string(), "alcance": alcance}),
        Some(Err(erro)) => json!({"erro": erro}),
    }
}

/// Onde o painel escuta, pelo endereço configurado:
/// - vazio, `localhost` ou um IP de loopback: só este computador;
/// - um IPv4 deste computador: só esse endereço;
/// - outro IPv4 (que chega por NAT ou roteador, como o IP público de uma VPS) ou um domínio:
///   todas as redes deste computador.
pub(super) fn escuta_do_endereco(endereco: &str) -> (Ipv4Addr, &'static str) {
    let endereco = endereco.trim().trim_end_matches('.');
    if endereco.is_empty() || endereco.eq_ignore_ascii_case("localhost") {
        return (Ipv4Addr::LOCALHOST, "só este computador");
    }
    match endereco.parse::<Ipv4Addr>() {
        Ok(ip) if ip.is_loopback() => (ip, "só este computador"),
        Ok(ip) if ip.is_unspecified() => (ip, "todas as redes deste computador"),
        // Só um endereço deste computador aceita um socket: o teste não abre porta nenhuma.
        Ok(ip) if std::net::UdpSocket::bind((ip, 0)).is_ok() => (ip, "só este endereço"),
        _ => (Ipv4Addr::UNSPECIFIED, "todas as redes deste computador"),
    }
}

/// O link do painel web (ou do Baiacu Web, pelo caminho): o endereço e a porta configurados,
/// que são os mesmos em que a porta web escuta.
pub(super) fn link_painel(endereco: &str, porta: u16, caminho: &str) -> String {
    let endereco = endereco.trim();
    let host = if endereco.is_empty() { "localhost" } else { endereco };
    format!("https://{host}:{porta}{caminho}")
}

/// Onde fica cada parte no endereço da porta web, e o que está ligado. O caminho mais longo é
/// conferido primeiro: o que estiver na raiz atende tudo o que não for do outro.
pub(super) struct Rotas {
    painel: PainelWeb,
    baiacu: ClienteWeb,
    /// Vagas de navegadores do Baiacu Web (`ClienteWeb.limite`).
    vagas: Arc<tokio::sync::Semaphore>,
}

enum Destino<'a> {
    /// O resto do caminho, começando por `/`.
    Painel(&'a str),
    Baiacu(&'a str),
    /// O endereço sem a barra final (`/baiacu`) vai para o com a barra.
    Redirecionar(&'a str),
    /// Caminho de uma parte desligada (ou de nenhuma): 404, como se não existisse.
    Desligado,
}

impl Rotas {
    pub(super) fn new(painel: PainelWeb, baiacu: ClienteWeb) -> Self {
        let vagas = Arc::new(tokio::sync::Semaphore::new(usize::from(baiacu.limite.max(1))));
        Self { painel, baiacu, vagas }
    }

    fn destino<'a>(&'a self, caminho: &'a str) -> Destino<'a> {
        let mut partes = [
            (self.painel.caminho.as_str(), true, self.painel.ativo),
            (self.baiacu.caminho.as_str(), false, self.baiacu.ativo),
        ];
        partes.sort_by_key(|(prefixo, _, _)| std::cmp::Reverse(prefixo.len()));
        for (prefixo, painel, ativo) in partes {
            if prefixo.len() > 1 && caminho == &prefixo[..prefixo.len() - 1] {
                return if ativo { Destino::Redirecionar(prefixo) } else { Destino::Desligado };
            }
            if !caminho.starts_with(prefixo) {
                continue;
            }
            if !ativo {
                return Destino::Desligado;
            }
            // O prefixo termina em `/`: o resto começa nessa barra.
            let resto = &caminho[prefixo.len() - 1..];
            return if painel { Destino::Painel(resto) } else { Destino::Baiacu(resto) };
        }
        Destino::Desligado
    }
}

pub(super) async fn servir(
    motor: Arc<Motor>,
    web: PainelWeb,
    cliente_web: ClienteWeb,
    tls: SslAcceptor,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let (ip_escuta, alcance) = escuta_do_endereco(&web.endereco);
    // A porta ocupada por outro programa não derruba o painel de vez: ele tenta de novo, e os
    // painéis mostram o motivo enquanto isso.
    let escuta = loop {
        match TcpListener::bind((ip_escuta, web.porta)).await {
            Ok(escuta) => break escuta,
            Err(e) => {
                let mensagem = if e.kind() == io::ErrorKind::AddrInUse {
                    format!("A porta {} está em uso por outro programa.", web.porta)
                } else if e.kind() == io::ErrorKind::PermissionDenied {
                    format!("Sem permissão para usar a porta {} neste computador.", web.porta)
                } else {
                    format!("Não foi possível escutar em {ip_escuta}:{}: {e}", web.porta)
                };
                nucleo::registro::erro("servidor", &format!("painel_web=falhou {mensagem}"));
                eprintln!("Porta WEB: {mensagem} Nova tentativa em 15 segundos.");
                anotar_escuta(Some(Err(format!("{mensagem} Nova tentativa em 15 segundos."))));
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
        }
    };
    let local = escuta.local_addr()?;
    anotar_escuta(Some(Ok((local, alcance))));
    nucleo::registro::info("servidor", &format!("painel_web=ouvindo endereco={local}"));
    let link = link_painel(&web.endereco, web.porta, &web.caminho);
    if Config::ler().is_ok_and(|c| c.raiz.as_deref().is_none_or(|r| !config::existe_database(r)))
        && let Some(codigo) = codigo_instalacao()
    {
        eprintln!("Primeira configuração pelo navegador: {link}#instalacao={codigo}");
        if cfg!(not(windows)) {
            eprintln!("Sem navegador? Configure pelo terminal: docker compose exec baiacu baiacu-painel");
        }
    } else if web.ativo {
        eprintln!("Painel Servidor: {link}");
    }
    if cliente_web.ativo {
        eprintln!("Baiacu Cliente WEB: {}", link_painel(&web.endereco, web.porta, &cliente_web.caminho));
    }
    eprintln!("Porta WEB escutando em {local} ({alcance}).");
    let rotas = Arc::new(Rotas::new(web, cliente_web));
    let tls = Arc::new(tls);
    let vagas = Arc::new(tokio::sync::Semaphore::new(LIMITE_CONEXOES));
    loop {
        let (tcp, origem) = escuta.accept().await?;
        let Ok(vaga) = Arc::clone(&vagas).try_acquire_owned() else {
            continue;
        };
        let (motor, tls, rotas) = (Arc::clone(&motor), Arc::clone(&tls), Arc::clone(&rotas));
        tokio::spawn(async move {
            let _vaga = vaga;
            if let Err(e) = atender_conexao(tcp, origem, motor, tls, rotas).await
                && nucleo::registro::debug_ativo()
            {
                nucleo::registro::info("servidor", &format!("painel_web=conexao_encerrada {e}"));
            }
        });
    }
}

async fn atender_conexao(
    tcp: TcpStream,
    origem: SocketAddr,
    motor: Arc<Motor>,
    tls: Arc<SslAcceptor>,
    rotas: Arc<Rotas>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let _ = tcp.set_nodelay(true);
    let mut canal = timeout(PRAZO_HANDSHAKE, async {
        let mut canal = SslStream::new(Ssl::new(tls.context())?, tcp)?;
        Pin::new(&mut canal).accept().await.map_err(|e| erro(e.to_string()))?;
        Ok::<_, Box<dyn Error + Send + Sync>>(canal)
    })
    .await
    .map_err(|_| erro("TLS sem resposta"))??;
    // Uma conexão atende vários pedidos seguidos (os arquivos do painel).
    loop {
        let Some((pedido, sobra)) = ler_cabecalho(&mut canal).await? else {
            return Ok(());
        };
        let fechar = pedido.metodo == "POST"
            || pedido.cabecalho("connection").is_some_and(|c| c.eq_ignore_ascii_case("close"));
        let metodo = pedido.metodo.as_str();
        match rotas.destino(&pedido.caminho) {
            Destino::Redirecionar(para) => {
                responder(&mut canal, 301, "text/plain; charset=utf-8", b"", &[("Location", para.to_owned())]).await?;
            }
            Destino::Desligado => {
                responder(&mut canal, 404, "text/plain; charset=utf-8", b"Nao encontrado.", &[]).await?;
            }
            Destino::Painel(resto) => match (metodo, resto) {
                ("GET", "/ws") => return websocket(canal, &pedido, origem.ip(), motor).await,
                ("GET" | "HEAD", caminho) if caminho.starts_with("/baixar/") => {
                    let ficha = &caminho["/baixar/".len()..];
                    baixar(&mut canal, ficha, &pedido, origem.ip(), |dono| *dono == Dono::Painel).await?;
                }
                ("GET" | "POST", caminho) if caminho.starts_with("/enviar/") => {
                    enviar(&mut canal, &caminho["/enviar/".len()..], &pedido, sobra).await?;
                }
                ("GET" | "HEAD", caminho) => {
                    let raiz = config::pasta_painel_web();
                    let falta = "O Painel Servidor para o navegador não está instalado neste servidor.";
                    arquivo(&mut canal, raiz, &rotas.painel.caminho, caminho, &pedido, falta).await?;
                }
                _ => responder(&mut canal, 405, "text/plain; charset=utf-8", b"Metodo nao aceito.", &[]).await?,
            },
            Destino::Baiacu(resto) => match (metodo, resto) {
                ("GET", "/ws") => return ponte_web(canal, &pedido, origem.ip(), motor, &rotas).await,
                // O arquivo que este navegador pediu ao servidor (o mesmo cookie da sessão).
                ("GET" | "HEAD", caminho) if caminho.starts_with("/baixar/") => {
                    let ficha = &caminho["/baixar/".len()..];
                    match cookie_do_pc(&pedido).map(|pc| dispositivo_do_cookie(&pc)) {
                        Some(navegador) => {
                            let deste = |dono: &Dono| matches!(dono, Dono::Sessao { dispositivo, .. } if *dispositivo == navegador);
                            baixar(&mut canal, ficha, &pedido, origem.ip(), deste).await?;
                        }
                        None => {
                            let texto = "Abra o download pelo Baiacu neste navegador.";
                            responder(&mut canal, 403, "text/plain; charset=utf-8", texto.as_bytes(), &[]).await?;
                        }
                    }
                }
                ("GET" | "HEAD", caminho) => {
                    let raiz = config::pasta_baiacu_web();
                    let falta = "O Baiacu Cliente WEB não está instalado neste servidor.";
                    arquivo(&mut canal, raiz, &rotas.baiacu.caminho, caminho, &pedido, falta).await?;
                }
                _ => responder(&mut canal, 405, "text/plain; charset=utf-8", b"Metodo nao aceito.", &[]).await?,
            },
        }
        if fechar {
            return Ok(());
        }
    }
}

struct Pedido {
    metodo: String,
    caminho: String,
    /// O que vem depois do `?` no endereço (sem o `?`); vazio se não houver.
    consulta: String,
    cabecalhos: Vec<(String, String)>,
}

impl Pedido {
    fn cabecalho(&self, nome: &str) -> Option<&str> {
        self.cabecalhos.iter().find(|(n, _)| n == nome).map(|(_, v)| v.as_str())
    }
}

/// Lê o cabeçalho de um pedido HTTP. Devolve também o que já chegou do corpo.
async fn ler_cabecalho<C: AsyncRead + Unpin>(
    canal: &mut C,
) -> Result<Option<(Pedido, Vec<u8>)>, Box<dyn Error + Send + Sync>> {
    let mut lido = Vec::with_capacity(1024);
    let mut parte = [0u8; 4096];
    let fim = loop {
        if let Some(fim) = lido.windows(4).position(|j| j == b"\r\n\r\n") {
            break fim;
        }
        if lido.len() > LIMITE_CABECALHO {
            return Err(erro("cabeçalho grande demais"));
        }
        let n = match timeout(PRAZO_OCIOSO, canal.read(&mut parte)).await {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => return Err(e.into()),
            Err(_) => return Ok(None),
        };
        if n == 0 {
            return Ok(None);
        }
        lido.extend_from_slice(&parte[..n]);
    };
    let texto = std::str::from_utf8(&lido[..fim]).map_err(|_| erro("cabeçalho inválido"))?;
    let mut linhas = texto.split("\r\n");
    let primeira = linhas.next().unwrap_or_default();
    let mut partes = primeira.split(' ');
    let (Some(metodo), Some(alvo)) = (partes.next(), partes.next()) else {
        return Err(erro("pedido inválido"));
    };
    let sem_ancora = alvo.split('#').next().unwrap_or("/");
    let (caminho, consulta) = sem_ancora.split_once('?').unwrap_or((sem_ancora, ""));
    let (caminho, consulta) = (caminho.to_owned(), consulta.to_owned());
    let cabecalhos = linhas
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let sobra = lido[fim + 4..].to_vec();
    Ok(Some((Pedido { metodo: metodo.to_owned(), caminho, consulta, cabecalhos }, sobra)))
}

async fn responder<C: AsyncWrite + Unpin>(
    canal: &mut C,
    status: u16,
    tipo: &str,
    corpo: &[u8],
    extras: &[(&str, String)],
) -> io::Result<()> {
    cabecalho_resposta(canal, status, tipo, corpo.len() as u64, extras).await?;
    canal.write_all(corpo).await?;
    canal.flush().await
}

async fn cabecalho_resposta<C: AsyncWrite + Unpin>(
    canal: &mut C,
    status: u16,
    tipo: &str,
    tamanho: u64,
    extras: &[(&str, String)],
) -> io::Result<()> {
    let texto = match status {
        200 => "OK",
        301 => "Moved Permanently",
        304 => "Not Modified",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        416 => "Range Not Satisfiable",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let mut cabecalho = format!(
        "HTTP/1.1 {status} {texto}\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\n\
         Cache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n\
         Referrer-Policy: no-referrer\r\nStrict-Transport-Security: max-age=31536000\r\n",
        tamanho
    );
    for (nome, valor) in extras {
        cabecalho.push_str(&format!("{nome}: {valor}\r\n"));
    }
    cabecalho.push_str("\r\n");
    canal.write_all(cabecalho.as_bytes()).await
}

fn tipo_do_arquivo(caminho: &Path) -> &'static str {
    match caminho.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Cabeçalhos de todos os arquivos do painel. O isolamento de origem (COOP + COEP) fecha a
/// página para janelas e recursos de outra origem; o painel só carrega arquivos do próprio
/// servidor. Ele foi posto para o Skwasm desenhar em outra linha de execução, mas desde a
/// 1.1.1.2 o desenho é do CanvasKit (web/flutter_bootstrap.js): o Skwasm com vários threads
/// perdia letras nos campos e chegou a travar a aba.
const ISOLAMENTO: [(&str, &str); 3] = [
    ("Cross-Origin-Opener-Policy", "same-origin"),
    ("Cross-Origin-Embedder-Policy", "require-corp"),
    ("Cross-Origin-Resource-Policy", "same-origin"),
];

/// Identifica a versão do arquivo entregue (tamanho e data de alteração), para o navegador
/// conferir com `If-None-Match` e reaproveitar o que já baixou.
fn etiqueta(dados: &std::fs::Metadata, comprimido: bool) -> String {
    let alterado = dados
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("\"{:x}-{alterado:x}{}\"", dados.len(), if comprimido { "-gz" } else { "" })
}

/// O navegador aceita gzip (`Accept-Encoding`, sem `gzip;q=0`).
fn aceita_gzip(pedido: &Pedido) -> bool {
    pedido.cabecalho("accept-encoding").is_some_and(|aceitos| {
        aceitos.split(',').any(|item| {
            let mut partes = item.split(';').map(str::trim);
            partes.next().is_some_and(|nome| nome.eq_ignore_ascii_case("gzip"))
                && !partes.any(|p| p.replace(' ', "").eq_ignore_ascii_case("q=0"))
        })
    })
}

/// Os arquivos do painel ou do Baiacu Web (`raiz`). Nada fora da pasta é entregue. Quando a
/// compilação deixou a cópia comprimida (`<arquivo>.gz`) e o navegador aceita, ela vai no lugar
/// do original. O `index.html` da raiz sai com o `<base href>` do caminho configurado (`prefixo`):
/// a compilação sai para a raiz (`/`) e o mesmo pacote serve em `/baiacu/` ou `/admin/`.
async fn arquivo<C: AsyncWrite + Unpin>(
    canal: &mut C,
    raiz: Option<PathBuf>,
    prefixo: &str,
    caminho: &str,
    pedido: &Pedido,
    falta: &str,
) -> io::Result<()> {
    let so_cabecalho = pedido.metodo == "HEAD";
    let Some(raiz) = raiz.and_then(|p| p.canonicalize().ok()) else {
        return responder(canal, 404, "text/plain; charset=utf-8", falta.as_bytes(), &[]).await;
    };
    let relativo = match percent_decode(caminho.trim_start_matches('/')) {
        Some(r) if !r.split('/').any(|p| p == ".." || p.contains('\\') || p.contains('\0')) => r,
        _ => return responder(canal, 400, "text/plain; charset=utf-8", b"Caminho invalido.", &[]).await,
    };
    let mut alvo = raiz.join(if relativo.is_empty() { "index.html" } else { &relativo });
    if alvo.is_dir() {
        alvo = alvo.join("index.html");
    }
    let alvo = match alvo.canonicalize() {
        Ok(a) if a.starts_with(&raiz) && a.is_file() => a,
        _ => return responder(canal, 404, "text/plain; charset=utf-8", b"Nao encontrado.", &[]).await,
    };
    let tipo = tipo_do_arquivo(&alvo);
    if tipo == "application/octet-stream"
        && !matches!(alvo.extension().and_then(|e| e.to_str()), Some("bin"))
    {
        return responder(canal, 404, "text/plain; charset=utf-8", b"Nao encontrado.", &[]).await;
    }
    let mut extras: Vec<(&str, String)> =
        ISOLAMENTO.iter().map(|(nome, valor)| (*nome, (*valor).to_owned())).collect();
    if alvo.parent() == Some(raiz.as_path()) && alvo.file_name().is_some_and(|n| n == "index.html") {
        return pagina_inicial(canal, &alvo, prefixo, pedido, extras).await;
    }
    extras.push(("Vary", "Accept-Encoding".to_owned()));
    let comprimido = if aceita_gzip(pedido) {
        let mut nome = alvo.clone().into_os_string();
        nome.push(".gz");
        let gz = PathBuf::from(nome);
        // A cópia comprimida também precisa estar dentro da pasta do painel.
        match gz.canonicalize() {
            Ok(gz) if gz.starts_with(&raiz) && gz.is_file() => Some(gz),
            _ => None,
        }
    } else {
        None
    };
    let entregue = comprimido.as_deref().unwrap_or(&alvo);
    let mut arquivo = tokio::fs::File::open(entregue).await?;
    let dados = arquivo.metadata().await?;
    let versao = etiqueta(&dados, comprimido.is_some());
    extras.push(("ETag", versao.clone()));
    if comprimido.is_some() {
        extras.push(("Content-Encoding", "gzip".to_owned()));
    }
    let igual = pedido
        .cabecalho("if-none-match")
        .is_some_and(|pedidas| pedidas.split(',').any(|e| e.trim() == versao || e.trim() == "*"));
    if igual {
        // Sem corpo: o tamanho informado é o do arquivo que o navegador já tem.
        cabecalho_resposta(canal, 304, tipo, dados.len(), &extras).await?;
        return canal.flush().await;
    }
    cabecalho_resposta(canal, 200, tipo, dados.len(), &extras).await?;
    if !so_cabecalho {
        // Blocos do tamanho de um registro TLS: menos gravações para os arquivos grandes.
        let mut leitor = tokio::io::BufReader::with_capacity(64 * 1024, &mut arquivo);
        tokio::io::copy_buf(&mut leitor, canal).await?;
    }
    canal.flush().await
}

/// O `index.html` com o `<base href>` do caminho em que a tela está, sem cópia comprimida (é
/// pequeno e o conteúdo muda com o caminho). A versão (ETag) inclui o caminho.
async fn pagina_inicial<C: AsyncWrite + Unpin>(
    canal: &mut C,
    alvo: &Path,
    prefixo: &str,
    pedido: &Pedido,
    mut extras: Vec<(&str, String)>,
) -> io::Result<()> {
    let texto = tokio::fs::read_to_string(alvo).await?;
    let texto = texto.replacen(r#"<base href="/">"#, &format!(r#"<base href="{prefixo}">"#), 1);
    let versao = format!("\"{}\"", hex::encode(&openssl::sha::sha256(texto.as_bytes())[..12]));
    extras.push(("ETag", versao.clone()));
    let igual = pedido
        .cabecalho("if-none-match")
        .is_some_and(|pedidas| pedidas.split(',').any(|e| e.trim() == versao || e.trim() == "*"));
    if igual {
        cabecalho_resposta(canal, 304, "text/html; charset=utf-8", texto.len() as u64, &extras).await?;
        return canal.flush().await;
    }
    if pedido.metodo == "HEAD" {
        cabecalho_resposta(canal, 200, "text/html; charset=utf-8", texto.len() as u64, &extras).await?;
        return canal.flush().await;
    }
    responder(canal, 200, "text/html; charset=utf-8", texto.as_bytes(), &extras).await
}

fn percent_decode(texto: &str) -> Option<String> {
    let bytes = texto.as_bytes();
    let mut saida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = texto.get(i + 1..i + 3)?;
            saida.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            saida.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(saida).ok()
}

/// O tipo de um arquivo baixado, pelo nome.
fn tipo_do_download(nome: &str) -> &'static str {
    match nome.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "zip" => "application/zip",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "csv" => "text/csv; charset=utf-8",
        "pdf" => "application/pdf",
        "log" | "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// `Content-Disposition` com o nome do arquivo: em ASCII para todos os navegadores e completo
/// (acentos) em `filename*`.
fn disposicao(nome: &str) -> String {
    let ascii: String = nome
        .chars()
        .map(|c| if c.is_ascii_graphic() && !matches!(c, '"' | '\\' | ';') || c == ' ' { c } else { '_' })
        .collect();
    let codificado: String = nome
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{codificado}")
}

/// A faixa que o navegador pediu (`Range: bytes=...`) para um arquivo de `total` bytes.
#[derive(Debug, PartialEq, Eq)]
enum Faixa {
    /// Sem faixa (ou uma que não é atendida, como várias faixas): o arquivo inteiro.
    Inteiro,
    /// Do byte `.0` até antes do `.1`.
    Parte(u64, u64),
    /// Fora do arquivo: 416.
    Fora,
}

fn faixa_pedida(valor: Option<&str>, total: u64) -> Faixa {
    let Some(especificacao) = valor.and_then(|v| v.trim().strip_prefix("bytes=")) else {
        return Faixa::Inteiro;
    };
    if especificacao.contains(',') {
        return Faixa::Inteiro;
    }
    let Some((a, b)) = especificacao.trim().split_once('-') else {
        return Faixa::Inteiro;
    };
    let (a, b) = (a.trim(), b.trim());
    let numero = |s: &str| s.parse::<u64>().ok();
    match (a.is_empty(), b.is_empty()) {
        // Os últimos `b` bytes.
        (true, false) => match numero(b) {
            Some(0) => Faixa::Fora,
            Some(n) => Faixa::Parte(total.saturating_sub(n), total),
            None => Faixa::Inteiro,
        },
        (false, _) => match (numero(a), if b.is_empty() { Some(None) } else { numero(b).map(Some) }) {
            (Some(inicio), Some(_)) if inicio >= total => Faixa::Fora,
            (Some(inicio), Some(None)) => Faixa::Parte(inicio, total),
            (Some(inicio), Some(Some(ultimo))) if ultimo >= inicio => Faixa::Parte(inicio, (ultimo + 1).min(total)),
            _ => Faixa::Inteiro,
        },
        (true, true) => Faixa::Inteiro,
    }
}

/// O identificador do navegador no servidor: o mesmo que a porta dos computadores calcula do
/// cabeçalho `x-baiacu-dispositivo` (o cookie `baiacu_pc`).
fn dispositivo_do_cookie(pc: &str) -> String {
    hex::encode(&openssl::sha::sha256(pc.as_bytes())[..16])
}

/// Entrega o arquivo de uma ficha a quem `pode` (o painel, ou o navegador da sessão que o
/// pediu), com retomada: `Range` e `If-Range` (a etiqueta muda se o arquivo mudar). O arquivo é
/// lido aos blocos; enquanto a cópia anda, a ficha não vence, e uma queda no meio não apaga
/// nada (o navegador retoma de onde parou). O arquivo sai pela ficha: depois de 30 minutos sem
/// uso, ou quando quem pediu termina ou cancela.
async fn baixar<C: AsyncWrite + Unpin>(
    canal: &mut C,
    ficha: &str,
    pedido: &Pedido,
    ip: IpAddr,
    pode: impl FnOnce(&Dono) -> bool,
) -> io::Result<()> {
    let curta = ficha.get(..8).unwrap_or(ficha);
    let Some(uso) = transferencias::abrir(ficha, pode) else {
        nucleo::registro::info("servidor", &format!("transferencia=download_recusado ficha={curta} origem={ip}"));
        let texto = "Este download não está mais disponível (ficou 30 minutos sem uso ou foi cancelado). Gere o arquivo de novo.";
        return responder(canal, 404, "text/plain; charset=utf-8", texto.as_bytes(), &[]).await;
    };
    let total = uso.tamanho;
    // `If-Range`: a faixa só vale se o arquivo ainda for o mesmo; senão vai o arquivo inteiro.
    let mesmo = pedido.cabecalho("if-range").is_none_or(|v| v.trim() == uso.etiqueta);
    let faixa = if mesmo { faixa_pedida(pedido.cabecalho("range"), total) } else { Faixa::Inteiro };
    let tipo = tipo_do_download(&uso.nome);
    let mut extras: Vec<(&str, String)> = vec![
        ("Content-Disposition", disposicao(&uso.nome)),
        ("Cache-Control", "no-store".to_owned()),
        ("Accept-Ranges", "bytes".to_owned()),
        ("ETag", uso.etiqueta.clone()),
    ];
    let (status, inicio, fim) = match faixa {
        Faixa::Inteiro => (200, 0, total),
        Faixa::Parte(a, b) => {
            extras.push(("Content-Range", format!("bytes {a}-{}/{total}", b.saturating_sub(1))));
            (206, a, b)
        }
        Faixa::Fora => {
            extras.push(("Content-Range", format!("bytes */{total}")));
            return responder(canal, 416, "text/plain; charset=utf-8", b"", &extras).await;
        }
    };
    cabecalho_resposta(canal, status, tipo, fim - inicio, &extras).await?;
    if pedido.metodo == "HEAD" {
        return canal.flush().await;
    }
    nucleo::registro::info(
        "servidor",
        &format!("transferencia=download_inicio ficha={curta} origem={ip} inicio={inicio} tamanho={total}"),
    );
    let resultado = async {
        let mut arquivo = tokio::fs::File::open(&uso.caminho).await?;
        tokio::io::AsyncSeekExt::seek(&mut arquivo, io::SeekFrom::Start(inicio)).await?;
        let mut bloco = vec![0u8; BLOCO_DOWNLOAD];
        let mut faltam = fim - inicio;
        let mut tocado = Instant::now();
        while faltam > 0 {
            let limite = (faltam as usize).min(bloco.len());
            let n = arquivo.read(&mut bloco[..limite]).await?;
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "arquivo menor que o esperado"));
            }
            // Um navegador que parou de receber por um minuto é dado como perdido: a ficha
            // continua, e o download retoma depois.
            timeout(PRAZO_OCIOSO, canal.write_all(&bloco[..n]))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "navegador parado"))??;
            faltam -= n as u64;
            if tocado.elapsed() > Duration::from_secs(5) {
                uso.tocar();
                tocado = Instant::now();
            }
        }
        canal.flush().await
    }
    .await;
    let enviados = match &resultado {
        Ok(()) => "completo".to_owned(),
        Err(e) => format!("interrompido ({e})"),
    };
    nucleo::registro::info(
        "servidor",
        &format!("transferencia=download_fim ficha={curta} origem={ip} inicio={inicio} fim={fim} resultado={enviados}"),
    );
    resultado
}

/// O que vem num parâmetro da consulta do endereço (`?inicio=10`).
fn parametro<'a>(pedido: &'a Pedido, nome: &str) -> Option<&'a str> {
    pedido.consulta.split('&').filter_map(|par| par.split_once('=')).find(|(n, _)| *n == nome).map(|(_, v)| v)
}

fn json_recebido(recebido: u64, total: u64) -> Vec<u8> {
    json!({"recebido": recebido, "total": total}).to_string().into_bytes()
}

/// Recebe, aos pedaços, o backup a restaurar (ficha pedida no painel com `preparar_envio`).
/// `GET`: quanto já chegou. `POST ?inicio=N`: o pedaço que começa em N (se N não for o que já
/// chegou, 409 com o que chegou, para o painel continuar dali). Uma queda no meio não perde o
/// que chegou: o painel pergunta e continua.
async fn enviar<C: AsyncRead + AsyncWrite + Unpin>(
    canal: &mut C,
    ficha: &str,
    pedido: &Pedido,
    sobra: Vec<u8>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let curta = ficha.get(..8).unwrap_or(ficha);
    let vencido = "Este envio não está mais disponível (ficou 30 minutos sem uso). Escolha o arquivo de novo.";
    if pedido.metodo == "GET" {
        match transferencias::situacao_envio(ficha) {
            Some((recebido, total)) => responder(canal, 200, "application/json", &json_recebido(recebido, total), &[]).await?,
            None => responder(canal, 404, "text/plain; charset=utf-8", vencido.as_bytes(), &[]).await?,
        }
        return Ok(());
    }
    let inicio: u64 = parametro(pedido, "inicio").and_then(|v| v.parse().ok()).unwrap_or(0);
    let tamanho: u64 = pedido
        .cabecalho("content-length")
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| erro("tamanho ausente"))?;
    if inicio.saturating_add(tamanho) > LIMITE_ENVIO {
        responder(canal, 413, "text/plain; charset=utf-8", b"Arquivo grande demais.", &[]).await?;
        return Ok(());
    }
    let mut uso = match transferencias::abrir_envio(ficha, inicio) {
        Ok(uso) => uso,
        Err(None) => {
            responder(canal, 403, "text/plain; charset=utf-8", vencido.as_bytes(), &[]).await?;
            return Ok(());
        }
        Err(Some(recebido)) => {
            let total = transferencias::situacao_envio(ficha).map_or(0, |(_, t)| t);
            responder(canal, 409, "application/json", &json_recebido(recebido, total), &[]).await?;
            return Ok(());
        }
    };
    let resultado = async {
        let primeiro = sobra.len().min(tamanho as usize);
        uso.gravar(&sobra[..primeiro])?;
        let mut faltam = tamanho - primeiro as u64;
        let mut parte = vec![0u8; 64 * 1024];
        while faltam > 0 {
            let limite = (faltam as usize).min(parte.len());
            let n = timeout(PRAZO_OCIOSO, canal.read(&mut parte[..limite])).await
                .map_err(|_| erro("envio parado"))??;
            if n == 0 {
                return Err(erro("envio interrompido"));
            }
            uso.gravar(&parte[..n])?;
            faltam -= n as u64;
        }
        uso.concluir()?;
        Ok::<(), Box<dyn Error + Send + Sync>>(())
    }
    .await;
    drop(uso);
    let (recebido, total) = transferencias::situacao_envio(ficha).unwrap_or_default();
    if let Err(e) = resultado {
        nucleo::registro::info(
            "servidor",
            &format!("transferencia=envio_interrompido ficha={curta} inicio={inicio} recebido={recebido} motivo={e}"),
        );
        return Err(e);
    }
    responder(canal, 200, "application/json", &json_recebido(recebido, total), &[]).await?;
    Ok(())
}

// ------------------------------------------------------------------------------------------- //
// WebSocket do painel
// ------------------------------------------------------------------------------------------- //

/// Quem está nesta conexão do painel web.
pub(super) struct Sessao {
    usuario: Option<Value>,
    ip: IpAddr,
    terminal: bool,
}

impl Sessao {
    #[cfg(target_os = "linux")]
    pub(super) fn terminal() -> Self {
        Self { usuario: None, ip: Ipv4Addr::LOCALHOST.into(), terminal: true }
    }
}

// ------------------------------------------------------------------------------------------- //
// Baiacu Web: a ponte do navegador para a porta dos computadores
// ------------------------------------------------------------------------------------------- //

/// O identificador deste navegador no cookie `baiacu_pc` (64 hex), se veio.
/// A aba do navegador que abriu o WebSocket (`ws?aba=<32 hex>`). A mesma aba manda sempre o
/// mesmo valor, e é ele que deixa a sessão ser retomada depois de uma queda da conexão.
fn aba_do_pedido(pedido: &Pedido) -> Option<String> {
    pedido
        .consulta
        .split('&')
        .filter_map(|par| par.split_once('='))
        .find(|(nome, _)| *nome == "aba")
        .map(|(_, valor)| valor.to_ascii_lowercase())
        .filter(|v| v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn cookie_do_pc(pedido: &Pedido) -> Option<String> {
    pedido
        .cabecalhos
        .iter()
        .filter(|(nome, _)| nome == "cookie")
        .flat_map(|(_, valor)| valor.split(';'))
        .filter_map(|par| par.trim().split_once('='))
        .find(|(nome, _)| *nome == "baiacu_pc")
        .map(|(_, valor)| valor.trim().to_ascii_lowercase())
        .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Como o navegador aparece na lista de computadores: "Navegador: Edge no Windows".
pub(super) fn nome_do_navegador(agente: &str) -> String {
    let navegador = if agente.contains("Edg/") || agente.contains("Edge/") {
        "Edge"
    } else if agente.contains("OPR/") || agente.contains("Opera") {
        "Opera"
    } else if agente.contains("Firefox/") {
        "Firefox"
    } else if agente.contains("Chrome/") || agente.contains("Chromium/") {
        "Chrome"
    } else if agente.contains("Safari/") {
        "Safari"
    } else {
        "outro navegador"
    };
    let sistema = if agente.contains("Windows") {
        "Windows"
    } else if agente.contains("Android") {
        "Android"
    } else if agente.contains("iPhone") || agente.contains("iPad") {
        "iOS"
    } else if agente.contains("CrOS") {
        "ChromeOS"
    } else if agente.contains("Mac OS X") || agente.contains("Macintosh") {
        "macOS"
    } else if agente.contains("Linux") {
        "Linux"
    } else {
        ""
    };
    if sistema.is_empty() {
        format!("Navegador: {navegador}")
    } else {
        format!("Navegador: {navegador} no {sistema}")
    }
}

/// Fecha o WebSocket do navegador com um motivo que a tela mostra (o navegador não lê o status
/// de um pedido recusado, só o código e o motivo do fechamento).
async fn fechar_navegador<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
    codigo: u16,
    motivo: &str,
) {
    use tokio_tungstenite::tungstenite::protocol::{CloseFrame, frame::coding::CloseCode};
    let quadro = CloseFrame { code: CloseCode::from(codigo), reason: motivo.to_owned().into() };
    let _ = timeout(Duration::from_secs(5), socket.close(Some(quadro))).await;
}

/// O motivo, para a tela, de a porta dos computadores ter recusado o navegador.
fn motivo_da_recusa(status: u16) -> &'static str {
    match status {
        428 => "Este navegador aguarda a aprovação do administrador do servidor.",
        403 => "Este navegador está bloqueado no servidor.",
        503 => "O servidor está indisponível no momento. Tente de novo em instantes.",
        401 => "O servidor recusou a conexão. Avise o administrador do servidor.",
        _ => "Não foi possível conectar ao servidor. Tente de novo em instantes.",
    }
}

async fn ponte_web(
    mut canal: Canal,
    pedido: &Pedido,
    ip: IpAddr,
    motor: Arc<Motor>,
    rotas: &Rotas,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let web = &rotas.baiacu;
    let origem_valida = pedido.cabecalho("host").zip(pedido.cabecalho("origin"))
        .is_some_and(|(host, origem)| origem.eq_ignore_ascii_case(&format!("https://{host}")));
    if !origem_valida {
        responder(&mut canal, 403, "text/plain; charset=utf-8", b"Origem invalida.", &[]).await?;
        return Ok(());
    }
    let chave = pedido.cabecalho("sec-websocket-key").ok_or_else(|| erro("sem chave"))?;
    if !pedido.cabecalho("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) {
        responder(&mut canal, 400, "text/plain; charset=utf-8", b"Use WebSocket.", &[]).await?;
        return Ok(());
    }
    // Sem cookie, este navegador ganha a identificação de um computador novo.
    let (pc, novo) = match cookie_do_pc(pedido) {
        Some(pc) => (pc, false),
        None => {
            let mut bytes = [0u8; 32];
            openssl::rand::rand_bytes(&mut bytes)?;
            (hex::encode(bytes), true)
        }
    };
    let aceite = STANDARD.encode(openssl::sha::sha1(
        format!("{chave}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    ));
    let mut resposta = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {aceite}\r\n"
    );
    if novo {
        // Um ano; o caminho do cookie é o do Baiacu Web, sem a barra final (exceto na raiz).
        let caminho = web.caminho.trim_end_matches('/');
        let caminho = if caminho.is_empty() { "/" } else { caminho };
        resposta.push_str(&format!(
            "Set-Cookie: baiacu_pc={pc}; Path={caminho}; Max-Age=31536000; HttpOnly; Secure; SameSite=Strict\r\n"
        ));
    }
    resposta.push_str("\r\n");
    canal.write_all(resposta.as_bytes()).await?;
    canal.flush().await?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(LIMITE_MENSAGEM))
        .max_frame_size(Some(LIMITE_MENSAGEM));
    let mut navegador = WebSocketStream::from_raw_socket(canal, Role::Server, Some(config)).await;
    let Ok(_vaga) = Arc::clone(&rotas.vagas).try_acquire_owned() else {
        fechar_navegador(&mut navegador, 4429, "O servidor atingiu o máximo de navegadores conectados. Tente de novo mais tarde.").await;
        return Ok(());
    };
    let agente: String = pedido.cabecalho("user-agent").unwrap_or_default().chars()
        .filter(|c| !c.is_control()).take(200).collect();
    let nome = nome_do_navegador(&agente);
    let aba = aba_do_pedido(pedido);
    let servidor = match conectar_porta_local(&motor, &pc, aba.as_deref(), &nome, &agente, ip).await {
        Ok(servidor) => servidor,
        Err(Recusa::Status(status)) => {
            nucleo::registro::info("servidor", &format!("baiacu_web=recusado origem={ip} status={status}"));
            fechar_navegador(&mut navegador, 4000 + status, motivo_da_recusa(status)).await;
            return Ok(());
        }
        Err(Recusa::Falha(e)) => {
            nucleo::registro::erro("servidor", &format!("baiacu_web=falhou origem={ip} {e}"));
            fechar_navegador(&mut navegador, 4500, motivo_da_recusa(0)).await;
            return Ok(());
        }
    };
    nucleo::registro::info("servidor", &format!("baiacu_web=conectado origem={ip} navegador={nome}"));
    let inicio = Instant::now();
    let motivo = copiar_quadros(navegador, servidor).await;
    nucleo::registro::info(
        "servidor",
        &format!(
            "baiacu_web=encerrado origem={ip} duracao_s={} motivo={motivo}",
            inicio.elapsed().as_secs()
        ),
    );
    Ok(())
}

enum Recusa {
    /// A porta dos computadores respondeu com este status HTTP (aguardando aprovação, bloqueado...).
    Status(u16),
    Falha(Box<dyn Error + Send + Sync>),
}

type SocketLocal = WebSocketStream<SslStream<TcpStream>>;

/// Abre a porta dos computadores em 127.0.0.1, conferindo que do outro lado está o próprio
/// servidor (o certificado dele), com os cabeçalhos que o navegador não consegue mandar.
async fn conectar_porta_local(
    motor: &Motor,
    pc: &str,
    aba: Option<&str>,
    nome: &str,
    agente: &str,
    ip: IpAddr,
) -> Result<SocketLocal, Recusa> {
    use openssl::ssl::{SslConnector, SslMethod, SslVerifyMode};
    use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue};
    let falha = |e: Box<dyn Error + Send + Sync>| Recusa::Falha(e);
    let (codigo, certificado, porta) = motor.credencial_da_ponte();
    let tcp = timeout(PRAZO_HANDSHAKE, TcpStream::connect((Ipv4Addr::LOCALHOST, porta)))
        .await
        .map_err(|_| falha(erro("a porta dos computadores não respondeu")))?
        .map_err(|e| falha(e.into()))?;
    let _ = tcp.set_nodelay(true);
    let mut tls = SslConnector::builder(SslMethod::tls_client()).map_err(|e| falha(e.into()))?;
    // O certificado do servidor é próprio (não tem autoridade): ele é conferido pelo hash, depois.
    tls.set_verify(SslVerifyMode::NONE);
    let ssl = tls.build().configure().and_then(|c| c.verify_hostname(false).into_ssl("localhost"))
        .map_err(|e| falha(e.into()))?;
    let mut canal = SslStream::new(ssl, tcp).map_err(|e| falha(e.into()))?;
    timeout(PRAZO_HANDSHAKE, Pin::new(&mut canal).connect())
        .await
        .map_err(|_| falha(erro("TLS da porta dos computadores sem resposta")))?
        .map_err(|e| falha(erro(e.to_string())))?;
    let confere = canal.ssl().peer_certificate().and_then(|c| c.to_der().ok())
        .is_some_and(|der| openssl::memcmp::eq(&openssl::sha::sha256(&der), &certificado));
    if !confere {
        return Err(falha(erro("o certificado da porta dos computadores não é o deste servidor")));
    }
    let mut pedido = format!("wss://127.0.0.1:{porta}/v1/baiacu")
        .into_client_request()
        .map_err(|e| falha(e.into()))?;
    // A aba que o navegador informou (a mesma em cada reconexão); sem ela, uma aba nova.
    let aba = match aba {
        Some(aba) => aba.to_owned(),
        None => {
            let mut bytes = [0u8; 16];
            openssl::rand::rand_bytes(&mut bytes).map_err(|e| falha(e.into()))?;
            hex::encode(bytes)
        }
    };
    let cabecalhos = pedido.headers_mut();
    let mut por = |nome: &'static str, valor: String| -> Result<(), Recusa> {
        let valor = HeaderValue::from_str(&valor).map_err(|e| Recusa::Falha(e.into()))?;
        cabecalhos.insert(nome, valor);
        Ok(())
    };
    por("authorization", format!("Bearer {codigo}"))?;
    por("x-baiacu-cliente", aba)?;
    por("x-baiacu-dispositivo", pc.to_owned())?;
    por("x-baiacu-nome-pc", nome.to_owned())?;
    por("x-baiacu-versao", nucleo::atualizacao::VERSAO.to_owned())?;
    // Só letras ASCII visíveis num cabeçalho: o resto do User-Agent sai.
    por("x-baiacu-sistema", agente.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').collect())?;
    por("x-baiacu-ip", ip.to_string())?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(LIMITE_RESPOSTA))
        .max_frame_size(Some(LIMITE_RESPOSTA));
    match timeout(
        PRAZO_HANDSHAKE,
        tokio_tungstenite::client_async_with_config(pedido, canal, Some(config)),
    )
    .await
    {
        Err(_) => Err(falha(erro("a porta dos computadores não respondeu ao WebSocket"))),
        Ok(Ok((socket, _))) => Ok(socket),
        Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resposta))) => {
            Err(Recusa::Status(resposta.status().as_u16()))
        }
        Ok(Err(e)) => Err(falha(e.into())),
    }
}

/// Copia as mensagens nos dois sentidos, sem abrir. Os pings de cada lado ficam em cada trecho
/// (a biblioteca responde sozinha); o navegador recebe um ping a cada 30 s e, calado por 90 s,
/// é dado como perdido. Quando um lado fecha, o outro fecha junto. Devolve o motivo, para o log.
async fn copiar_quadros(navegador: WebSocketStream<Canal>, servidor: SocketLocal) -> String {
    let (mut para_navegador, mut do_navegador) = navegador.split();
    let (mut para_servidor, mut do_servidor) = servidor.split();
    let mut batida = tokio::time::interval(Duration::from_secs(30));
    batida.tick().await;
    let mut ultimo_sinal = Instant::now();
    let motivo = loop {
        tokio::select! {
            mensagem = do_navegador.next() => {
                ultimo_sinal = Instant::now();
                match mensagem {
                    Some(Ok(m @ (Message::Text(_) | Message::Binary(_)))) => {
                        if let Err(e) = para_servidor.send(m).await { break format!("envio_ao_servidor ({e})"); }
                    }
                    Some(Ok(Message::Close(_))) | None => break "navegador_fechou".to_owned(),
                    Some(Err(e)) => break format!("erro_do_navegador ({e})"),
                    Some(Ok(_)) => {}
                }
            }
            mensagem = do_servidor.next() => {
                match mensagem {
                    Some(Ok(m @ (Message::Text(_) | Message::Binary(_)))) => {
                        if let Err(e) = para_navegador.send(m).await { break format!("envio_ao_navegador ({e})"); }
                    }
                    Some(Ok(Message::Close(quadro))) => {
                        let _ = para_navegador.send(Message::Close(quadro)).await;
                        break "servidor_fechou".to_owned();
                    }
                    None => break "servidor_fechou".to_owned(),
                    Some(Err(e)) => break format!("erro_do_servidor ({e})"),
                    Some(Ok(_)) => {}
                }
            }
            _ = batida.tick() => {
                if ultimo_sinal.elapsed() > Duration::from_secs(90) {
                    break "navegador_calado_90s".to_owned();
                }
                if let Err(e) = para_navegador.send(Message::Ping(Vec::new().into())).await {
                    break format!("ping_ao_navegador ({e})");
                }
            }
        }
    };
    let _ = para_servidor.close().await;
    let _ = para_navegador.close().await;
    motivo
}

pub(super) fn processar_pedido(pedido: Value, sessao: &Mutex<Sessao>, motor: &Motor) -> Value {
    let id = pedido["id"].clone();
    match serde_json::from_value::<Acao>(pedido) {
        Err(_) => json!({"id": id, "erro": "Pedido desconhecido."}),
        Ok(acao) => match atender(acao, sessao, motor) {
            Ok(valor) => json!({"id": id, "ok": valor}),
            Err(e) => match e.downcast_ref::<ErroTipado>() {
                Some(t) => json!({"id": id, "erro": t.mensagem, "tipo": t.tipo}),
                None => json!({"id": id, "erro": e.to_string()}),
            },
        },
    }
}

async fn websocket(
    mut canal: Canal,
    pedido: &Pedido,
    ip: IpAddr,
    motor: Arc<Motor>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let origem_valida = pedido.cabecalho("host").zip(pedido.cabecalho("origin"))
        .is_some_and(|(host, origem)| origem.eq_ignore_ascii_case(&format!("https://{host}")));
    if !origem_valida {
        responder(&mut canal, 403, "text/plain; charset=utf-8", b"Origem do painel invalida.", &[]).await?;
        return Ok(());
    }
    let chave = pedido.cabecalho("sec-websocket-key").ok_or_else(|| erro("sem chave"))?;
    if !pedido.cabecalho("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) {
        responder(&mut canal, 400, "text/plain; charset=utf-8", b"Use WebSocket.", &[]).await?;
        return Ok(());
    }
    let aceite = STANDARD.encode(openssl::sha::sha1(
        format!("{chave}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    ));
    let resposta = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {aceite}\r\n\r\n"
    );
    canal.write_all(resposta.as_bytes()).await?;
    canal.flush().await?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(LIMITE_MENSAGEM))
        .max_frame_size(Some(LIMITE_MENSAGEM));
    let socket = WebSocketStream::from_raw_socket(canal, Role::Server, Some(config)).await;
    let mut socket = socket;
    let sessao = Arc::new(Mutex::new(Sessao { usuario: None, ip, terminal: false }));
    nucleo::registro::info("servidor", &format!("painel_web=conectado origem={ip}"));
    while let Ok(Some(mensagem)) = timeout(PRAZO_OCIOSO, socket.next()).await {
        let texto = match mensagem {
            Ok(Message::Text(texto)) => texto.to_string(),
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => continue,
        };
        let Ok(pedido) = serde_json::from_str::<Value>(&texto) else {
            continue;
        };
        let (motor, sessao) = (Arc::clone(&motor), Arc::clone(&sessao));
        let resposta = tokio::task::spawn_blocking(move || processar_pedido(pedido, &sessao, &motor)).await?;
        timeout(PRAZO_OCIOSO, socket.send(Message::Text(resposta.to_string().into()))).await??;
    }
    let quem = sessao.lock().unwrap_or_else(PoisonError::into_inner).usuario.clone();
    if let Some(u) = quem {
        nucleo::registro::info(
            "servidor",
            &format!("painel_web=saiu usuario={}", u["login"].as_str().unwrap_or_default()),
        );
    }
    Ok(())
}

#[derive(Deserialize)]
struct LinhaTela {
    #[serde(default)]
    nivel: String,
    msg: String,
}

/// Os pedidos do painel web: os mesmos da ponte do painel local, menos o que só existe no
/// Windows (parar, instalar ou atualizar o serviço, escolher pastas no Explorer).
#[derive(Deserialize)]
#[serde(tag = "acao", rename_all = "snake_case")]
enum Acao {
    Estado {
        #[serde(default)]
        desde: u64,
    },
    RegistrarTela { linhas: Vec<LinhaTela> },
    Entrar { login: String, senha: String },
    Sair,
    Autorizar { login: String, senha: String },
    RedefinirMaster {
        senha_mestra: String,
        nova_senha: String,
        #[serde(default)]
        novo_login: String,
        #[serde(default)]
        novo_nome: String,
    },
    Iniciar,
    InstalarServico,
    /// Parar e atualizar o serviço não existem pelo navegador (os campos do pedido são ignorados).
    Parar {},
    #[cfg(target_os = "linux")]
    PausarConexao { pausado: bool, autorizacao: String },
    Reiniciar { #[serde(default)] autorizacao: String },
    SelecionarDatabase {
        pasta: PathBuf,
        #[serde(default)]
        autorizacao: String,
        #[serde(default)]
        instalacao: String,
    },
    CriarDatabase {
        nome: String,
        login: String,
        senha: String,
        confirma: String,
        #[serde(default)]
        codigo: String,
        #[serde(default)]
        pasta: Option<PathBuf>,
        #[serde(default)]
        autorizacao: String,
        #[serde(default)]
        instalacao: String,
    },
    Porta { porta: u16, #[serde(default)] autorizacao: String },
    /// Aba WEB, cartão Painel Servidor (sem caminho: fica o atual).
    PainelWeb {
        ativo: bool,
        #[serde(default)]
        endereco: String,
        porta: u16,
        #[serde(default)]
        caminho: Option<String>,
        #[serde(default)]
        autorizacao: String,
    },
    /// Aba WEB, cartão Baiacu Cliente WEB.
    ClienteWeb {
        ativo: bool,
        limite: u16,
        caminho: String,
        #[serde(default)]
        autorizacao: String,
    },
    Codigo,
    GerarCodigo { #[serde(default)] autorizacao: String },
    Aprovacao { ativa: bool, #[serde(default)] autorizacao: String },
    Liberar { computador: String, #[serde(default)] autorizacao: String },
    Bloquear { computador: String, #[serde(default)] autorizacao: String },
    Excluir { computador: String, #[serde(default)] autorizacao: String },
    VerificarAtualizacao,
    Atualizar {},
    DefinirRegras { regras: Value, #[serde(default)] autorizacao: String },
    Logs,
    BaixarLog { painel: bool, autorizacao: String },
    ConfigurarLogs {
        max_mb: u64,
        dias: u32,
        mascarar: bool,
        #[serde(default)]
        nivel: Option<String>,
        #[serde(default)]
        autorizacao: String,
    },
    ConferirNotas { login: String, senha: String },
    FazerBackup { login: String, senha: String, partes: Vec<String> },
    /// Uma ficha para enviar o arquivo do backup a restaurar (`POST /enviar/<ficha>`, aos
    /// pedaços). `tamanho`: o do arquivo (0: não informado, painel até a 1.1.1.1).
    PrepararEnvio {
        login: String,
        senha: String,
        #[serde(default)]
        tamanho: u64,
    },
    RestaurarBackup {
        login: String,
        senha: String,
        /// A ficha do envio.
        arquivo: String,
        senha_mestra: String,
        partes: Vec<String>,
    },
    TrocarSenhaMestra { login: String, senha: String },
}

/// Repassa ao motor e devolve o `ok` da resposta.
fn repassar(motor: &Motor, pedido: Value) -> Resultado {
    let resposta = motor.pedir(&pedido);
    match resposta.get("ok") {
        Some(valor) => Ok(valor.clone()),
        None => {
            let mensagem = resposta["erro"].as_str().unwrap_or("O servidor não concluiu o pedido.").to_owned();
            Err(match resposta["tipo"].as_str() {
                Some(tipo) if !tipo.is_empty() => tipado(tipo, mensagem),
                _ => erro(mensagem),
            })
        }
    }
}

fn so_no_windows() -> Box<dyn Error + Send + Sync> {
    if cfg!(windows) {
        erro("Pelo navegador isto não está disponível: use o painel do Baiacu NFS-e Server no computador do servidor.")
    } else {
        erro("No contêiner, isto é feito pelo Docker: para atualizar, extraia o pacote da versão nova na pasta do servidor e rode sh instalar.sh; para reiniciar, docker compose restart.")
    }
}

/// Uma operação demorada ou que mexe no database de cada vez.
fn exclusiva() -> Result<std::sync::MutexGuard<'static, ()>, Box<dyn Error + Send + Sync>> {
    static VEZ: Mutex<()> = Mutex::new(());
    VEZ.try_lock().map_err(|_| erro("Aguarde a operação em andamento terminar."))
}

fn configurado() -> bool {
    Config::ler().is_ok_and(|c| c.raiz.is_some())
}

fn atender(acao: Acao, sessao: &Mutex<Sessao>, motor: &Motor) -> Resultado {
    let (logado, ip, terminal) = {
        let dados = sessao.lock().unwrap_or_else(PoisonError::into_inner);
        (dados.usuario.clone(), dados.ip, dados.terminal)
    };
    let livre = matches!(
        acao,
        Acao::Estado { .. }
            | Acao::Entrar { .. }
            | Acao::RedefinirMaster { .. }
            | Acao::SelecionarDatabase { .. }
            | Acao::CriarDatabase { .. }
            | Acao::VerificarAtualizacao
    );
    if !livre && logado.is_none() {
        return Err(tipado("Login", "Entre no painel do servidor para continuar."));
    }
    // A confirmação de nível 4 (quem confirmou).
    let confirmado = |autorizacao: &str| -> Result<String, Box<dyn Error + Send + Sync>> {
        if logado.is_none() {
            return Err(tipado("Login", "Entre no painel do servidor para continuar."));
        }
        let r = repassar(motor, json!({"acao": "conferir_autorizacao", "autorizacao": autorizacao}))?;
        Ok(r["login"].as_str().unwrap_or_default().to_owned())
    };
    // Sem database que abra, criar ou escolher o database pede o código de instalação no
    // navegador; com ele, é uma alteração como as outras. O painel de terminal não pede o
    // código: o socket dele fica na pasta de dados (0600, do usuário do contêiner), e quem
    // chega nele (docker compose exec) já administra o Docker do servidor.
    let pode_configurar = |autorizacao: &str, instalacao: &str| -> Result<String, Box<dyn Error + Send + Sync>> {
        let database_ok = configurado()
            && repassar(motor, json!({"acao": "database_disponivel"}))
                .ok()
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        if database_ok {
            return confirmado(autorizacao);
        }
        if terminal || instalacao_confere(instalacao.trim()) {
            return Ok(String::new());
        }
        Err(erro("Para a primeira configuração pelo navegador, abra o endereço com o código de instalação que aparece no log do servidor (no contêiner: docker compose logs baiacu)."))
    };
    let registrar = |quem: &str, evento: &str| {
        let painel = if terminal { "painel_terminal" } else { "painel_web" };
        if quem.is_empty() {
            nucleo::registro::info("servidor", &format!("{painel}={evento}"));
        } else {
            nucleo::registro::info("servidor", &format!("{painel}={evento} usuario={quem}"));
        }
    };
    match acao {
        Acao::Estado { desde } if terminal && logado.is_none() => {
            let valor = estado(motor, None, desde);
            Ok(json!({
                "configurado": valor["configurado"],
                "database_ok": valor["database_ok"],
                "situacao": valor["situacao"],
            }))
        }
        Acao::Estado { desde } => Ok(estado(motor, logado, desde)),
        Acao::RegistrarTela { linhas } => {
            let quem = logado.as_ref().and_then(|u| u["login"].as_str()).unwrap_or_default().to_owned();
            for linha in linhas.iter().take(500) {
                let msg = linha.msg.replace(['\r', '\n'], " ");
                if msg.trim().is_empty() {
                    continue;
                }
                let nivel = match linha.nivel.as_str() {
                    "warning" => nucleo::registro::Nivel::Warning,
                    "error" => nucleo::registro::Nivel::Error,
                    _ => nucleo::registro::Nivel::Info,
                };
                let msg = if quem.is_empty() { format!("[web] {msg}") } else { format!("[web {quem}] {msg}") };
                nucleo::registro::registrar("painel.tela", nivel, &msg);
            }
            Ok(Value::Null)
        }
        Acao::Entrar { login, senha } => {
            conferir_tentativas(ip)?;
            let resultado = repassar(motor, json!({"acao": "entrar", "login": login, "senha": senha}));
            anotar_tentativa(ip, resultado.is_ok());
            if resultado.is_err() {
                std::thread::sleep(Duration::from_secs(1));
            }
            let usuario = resultado?;
            if terminal && usuario["nivel"].as_i64() != Some(4) {
                return Err(tipado("Nivel4", "O painel de terminal exige um usuário de nível 4."));
            }
            sessao.lock().unwrap_or_else(PoisonError::into_inner).usuario = Some(usuario.clone());
            registrar(usuario["login"].as_str().unwrap_or_default(), &format!("entrou origem={ip}"));
            Ok(usuario)
        }
        Acao::Sair => {
            sessao.lock().unwrap_or_else(PoisonError::into_inner).usuario = None;
            Ok(Value::Null)
        }
        Acao::Autorizar { login, senha } => {
            conferir_tentativas(ip)?;
            let resultado = repassar(motor, json!({"acao": "autorizar", "login": login, "senha": senha}));
            anotar_tentativa(ip, resultado.is_ok());
            if resultado.is_err() {
                std::thread::sleep(Duration::from_secs(1));
            }
            resultado
        }
        Acao::RedefinirMaster { senha_mestra, nova_senha, novo_login, novo_nome } => {
            conferir_tentativas(ip)?;
            let resultado = repassar(motor, json!({
                "acao": "redefinir_master", "senha_mestra": senha_mestra, "nova_senha": nova_senha,
                "novo_login": novo_login, "novo_nome": novo_nome,
            }));
            anotar_tentativa(ip, resultado.is_ok());
            if resultado.is_err() {
                std::thread::sleep(Duration::from_secs(1));
            }
            resultado
        }
        Acao::Codigo => repassar(motor, json!({"acao": "codigo"})),
        Acao::GerarCodigo { autorizacao } => {
            repassar(motor, json!({"acao": "gerar_codigo", "autorizacao": autorizacao}))
        }
        Acao::Aprovacao { ativa, autorizacao } => {
            repassar(motor, json!({"acao": "aprovacao", "ativa": ativa, "autorizacao": autorizacao}))
        }
        Acao::Liberar { computador, autorizacao } => {
            repassar(motor, json!({"acao": "liberar", "id": computador, "autorizacao": autorizacao}))
        }
        Acao::Bloquear { computador, autorizacao } => {
            repassar(motor, json!({"acao": "bloquear", "id": computador, "autorizacao": autorizacao}))
        }
        Acao::Excluir { computador, autorizacao } => {
            repassar(motor, json!({"acao": "excluir", "id": computador, "autorizacao": autorizacao}))
        }
        Acao::DefinirRegras { regras, autorizacao } => repassar(
            motor,
            json!({"acao": "definir_regras", "regras": regras, "autorizacao": autorizacao}),
        ),
        Acao::Logs => repassar(motor, json!({"acao": "logs"})),
        Acao::BaixarLog { painel, autorizacao } => {
            confirmado(&autorizacao)?;
            let pasta = if painel && cfg!(windows) { config::logs_painel()? } else { config::logs()? };
            let arquivo = nucleo::registro::arquivos_de_log(&pasta).into_iter()
                .filter(|a| a.caminho.parent() == Some(pasta.as_path()))
                .filter(|a| std::fs::symlink_metadata(&a.caminho).is_ok_and(|m| m.file_type().is_file()))
                .max_by_key(|a| a.modificado)
                .ok_or_else(|| erro("Ainda não há logs disponíveis."))?;
            let caminho = arquivo.caminho;
            if terminal {
                return Ok(json!({"arquivo": caminho}));
            }
            let nome = caminho.file_name().and_then(|n| n.to_str())
                .ok_or_else(|| erro("O nome do arquivo de log é inválido."))?.to_owned();
            let mut copia = tempfile::NamedTempFile::new_in(transferencias::pasta())?;
            std::io::copy(&mut std::fs::File::open(caminho)?, &mut copia)?;
            let (_, caminho) = copia.keep()?;
            let ficha = nova_ficha(&caminho, &nome)?;
            // Relativo ao caminho do painel (o `<base href>` da página).
            Ok(json!({"baixar": format!("baixar/{ficha}")}))
        }
        Acao::ConfigurarLogs { max_mb, dias, mascarar, nivel, autorizacao } => repassar(
            motor,
            json!({
                "acao": "configurar_logs", "max_mb": max_mb, "dias": dias, "mascarar": mascarar,
                "nivel": nivel, "autorizacao": autorizacao,
            }),
        ),
        Acao::ConferirNotas { login, senha } => {
            let _vez = exclusiva()?;
            repassar(motor, json!({"acao": "conferir_notas", "login": login, "senha": senha}))
        }
        Acao::FazerBackup { login, senha, partes } => {
            let _vez = exclusiva()?;
            let mut valor = repassar(
                motor,
                json!({"acao": "fazer_backup", "login": login, "senha": senha, "partes": partes}),
            )?;
            let caminho = PathBuf::from(valor["arquivo"].as_str().unwrap_or_default());
            if !caminho.is_file() {
                return Err(erro("O servidor não gerou o arquivo do backup."));
            }
            if terminal {
                return Ok(valor);
            }
            let nome = format!(
                "backup-baiacu-server-{}.zip",
                chrono::Local::now().format("%Y%m%d-%H%M%S")
            );
            let ficha = nova_ficha(&caminho, &nome)?;
            valor["baixar"] = json!(format!("baixar/{ficha}"));
            valor["arquivo"] = json!(nome);
            Ok(valor)
        }
        Acao::PrepararEnvio { login, senha, tamanho } => {
            conferir_tentativas(ip)?;
            let resultado = repassar(motor, json!({"acao": "autorizar", "login": login, "senha": senha}));
            anotar_tentativa(ip, resultado.is_ok());
            resultado?;
            if tamanho > LIMITE_ENVIO {
                return Err(erro("O backup passa de 8 GB, o maior aceito pelo navegador."));
            }
            let ficha = transferencias::criar_envio(tamanho)?;
            Ok(json!({"enviar": format!("enviar/{ficha}"), "ficha": ficha}))
        }
        Acao::RestaurarBackup { login, senha, arquivo, senha_mestra, partes } => {
            let _vez = exclusiva()?;
            // Pelo navegador, o backup enviado só sai do servidor quando a restauração dá
            // certo: senha mestra errada ou a conexão caída no fim do envio não obrigam a enviar
            // tudo de novo (ele fica até 30 minutos sem uso).
            let mut enviado = None;
            let caminho = if terminal {
                let caminho = Path::new(&arquivo).canonicalize()
                    .map_err(|_| erro("O arquivo do backup está indisponível."))?;
                exigir_pasta_do_servidor(&caminho)?;
                if !caminho.extension().and_then(std::ffi::OsStr::to_str)
                    .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
                {
                    return Err(erro("Escolha um arquivo ZIP dentro da pasta de dados."));
                }
                caminho
            } else {
                let pronto = transferencias::envio_pronto(&arquivo)
                    .ok_or_else(|| erro("O arquivo do backup não chegou inteiro ao servidor. Escolha o arquivo de novo."))?;
                enviado.insert(pronto).caminho.clone()
            };
            if !caminho.is_file() {
                return Err(erro("O arquivo do backup não chegou ao servidor. Escolha o arquivo de novo."));
            }
            let resultado = repassar(motor, json!({
                "acao": "restaurar_backup", "login": login, "senha": senha,
                "arquivo": caminho, "senha_mestra": senha_mestra, "partes": partes,
            }));
            if resultado.is_ok() && let Some(pronto) = enviado {
                pronto.concluir();
            }
            let mut valor = resultado?;
            // Os usuários agora são os do backup: quem estava no painel entra de novo, e o motor
            // reinicia (as sessões abertas usavam a chave antiga).
            sessao.lock().unwrap_or_else(PoisonError::into_inner).usuario = None;
            registrar(&login, "backup_restaurado");
            motor.reiniciar();
            valor["aviso"] = json!("O servidor está reiniciando. Entre de novo em alguns segundos.");
            Ok(valor)
        }
        Acao::TrocarSenhaMestra { login, senha } => {
            let _vez = exclusiva()?;
            let mut valor = repassar(motor, json!({"acao": "trocar_senha_mestra", "login": login, "senha": senha}))?;
            registrar(&login, "senha_mestra_trocada");
            motor.reiniciar();
            valor["aviso"] = json!("O servidor está reiniciando. Entre de novo em alguns segundos.");
            Ok(valor)
        }
        Acao::Iniciar => Ok(Value::Null),
        Acao::InstalarServico | Acao::Parar {} | Acao::Atualizar {} => Err(so_no_windows()),
        #[cfg(target_os = "linux")]
        Acao::PausarConexao { pausado, autorizacao } => {
            if !terminal {
                return Err(erro("Para pausar ou retomar a conexão do servidor, use o painel de terminal (baiacu-painel)."));
            }
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            let mut configuracao = Config::ler()?;
            if configuracao.conexao_pausada == pausado {
                return Ok(json!({"alterado": false}));
            }
            configuracao.conexao_pausada = pausado;
            configuracao.gravar()?;
            let evento = if pausado { "conexao_pausada" } else { "conexao_retomada" };
            registrar(&quem, evento);
            motor.reiniciar();
            Ok(json!({"alterado": true, "aviso": "O contêiner está reiniciando para aplicar a alteração."}))
        }
        // No Docker, o servidor procura a versão nova e mostra como atualizar (ele não se troca
        // sozinho). Sem login, só a última consulta guardada.
        #[cfg(not(windows))]
        Acao::VerificarAtualizacao => {
            let valor = if logado.is_some() {
                super::aviso_atualizacao::verificar(true).map_err(erro)?
            } else {
                super::aviso_atualizacao::ultima().unwrap_or(Value::Null)
            };
            Ok(valor)
        }
        #[cfg(windows)]
        Acao::VerificarAtualizacao => Ok(json!({
            "disponivel": false,
            "atual": nucleo::atualizacao::VERSAO,
            "web": true,
        })),
        Acao::Reiniciar { autorizacao } => {
            let quem = confirmado(&autorizacao)?;
            registrar(&quem, "servico_reiniciado");
            motor::painel_fez(&quem, "reiniciou o servidor".to_owned());
            motor.reiniciar();
            Ok(Value::Null)
        }
        Acao::Porta { porta, autorizacao } => {
            if porta == 0 {
                return Err(erro("Informe uma porta entre 1 e 65535."));
            }
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            let mut configuracao = Config::ler()?;
            if configuracao.porta_web_aberta() && configuracao.painel_web().porta == porta {
                return Err(erro("Esta porta é a porta HTTPS da aba WEB. Escolha outra."));
            }
            configuracao.porta = porta;
            configuracao.gravar()?;
            registrar(&quem, &format!("porta_alterada porta={porta}"));
            motor::painel_fez(&quem, format!("mudou a porta do servidor para {porta}"));
            motor.reiniciar();
            Ok(Value::Null)
        }
        Acao::ClienteWeb { ativo, limite, caminho, autorizacao } => {
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            let mut configuracao = Config::ler()?;
            configuracao.definir_cliente_web(ativo, limite, &caminho)?;
            registrar(&quem, &format!(
                "cliente_web_alterado ativo={} limite={limite} caminho={}",
                if ativo { "sim" } else { "nao" },
                configuracao.cliente_web().caminho,
            ));
            motor::painel_fez(&quem, if ativo {
                "alterou o Baiacu Cliente WEB".to_owned()
            } else {
                "desligou o Baiacu Cliente WEB".to_owned()
            });
            motor.reiniciar();
            Ok(json!({
                "cliente_web": configuracao.cliente_web(),
                "painel_web": configuracao.painel_web(),
                "aviso": "O servidor está reiniciando. Confira o endereço de acesso e tente de novo em alguns segundos.",
            }))
        }
        Acao::PainelWeb { ativo, endereco, porta, caminho, autorizacao } => {
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            let valor = mudar_painel_web(ativo, &endereco, porta, caminho.as_deref(), terminal)?;
            registrar(&quem, &format!(
                "painel_servidor_alterado ativo={} porta={porta} caminho={}",
                if ativo { "sim" } else { "nao" },
                valor["painel_web"]["caminho"].as_str().unwrap_or_default(),
            ));
            motor::painel_fez(&quem, if ativo {
                "alterou o Painel Servidor".to_owned()
            } else {
                "desligou o Painel Servidor".to_owned()
            });
            motor.reiniciar();
            Ok(valor)
        }
        Acao::SelecionarDatabase { pasta, autorizacao, instalacao } => {
            let _vez = exclusiva()?;
            let quem = pode_configurar(&autorizacao, &instalacao)?;
            let conferido = database::em_processo(&json!({"acao": "conferir", "pasta": pasta}))
                .map_err(|e| erro(e.to_string()))?;
            let raiz = PathBuf::from(conferido["raiz"].as_str().unwrap_or_default());
            exigir_pasta_do_servidor(&raiz)?;
            let mut configuracao = Config::ler()?;
            configuracao.raiz = Some(raiz.clone());
            configuracao.gravar()?;
            registrar(&quem, "database_selecionado");
            sessao.lock().unwrap_or_else(PoisonError::into_inner).usuario = None;
            motor.reiniciar();
            Ok(json!({"database": raiz.join("database"), "aviso": "O servidor está reiniciando com o database escolhido."}))
        }
        Acao::CriarDatabase { nome, login, senha, confirma, codigo, pasta, autorizacao, instalacao } => {
            let _vez = exclusiva()?;
            let quem = pode_configurar(&autorizacao, &instalacao)?;
            let codigo = database::conferir_master(&nome, &login, &senha, &confirma, &codigo)
                .map_err(|e| erro(e.to_string()))?;
            let raiz = match pasta {
                Some(pasta) => database::raiz_para_database_novo(&pasta).map_err(|e| erro(e.to_string()))?,
                None => {
                    let raiz = config::dados()?;
                    if config::existe_database(&raiz) {
                        return Err(erro(format!(
                            "Já existe um database em {}. Escolha outra pasta para o database novo.",
                            raiz.join("database").display()
                        )));
                    }
                    raiz
                }
            };
            exigir_pasta_do_servidor(&raiz)?;
            let criado = database::em_processo(&json!({
                "acao": "criar", "raiz": raiz, "nome": nome, "login": login, "senha": senha, "codigo": codigo,
            }))
            .map_err(|e| erro(e.to_string()))?;
            let senha_mestra = criado["senha_mestra"].as_str().unwrap_or_default().to_owned();
            let gravado = Config::ler().and_then(|mut c| {
                c.raiz = Some(raiz.clone());
                c.gravar()
            });
            if let Err(e) = gravado {
                let _ = database::em_processo(&json!({"acao": "desfazer", "raiz": raiz}));
                return Err(e.into());
            }
            registrar(&quem, "database_criado");
            // Quem acabou de criar a conta MASTER já está no painel (depois do reinício, entra
            // de novo com ela).
            sessao.lock().unwrap_or_else(PoisonError::into_inner).usuario = Some(json!({
                "login": login.trim().to_uppercase(),
                "nome": nome.trim().to_uppercase(),
                "nivel": 4,
            }));
            motor.reiniciar();
            Ok(json!({
                "senha_mestra": senha_mestra,
                "database": raiz.join("database"),
                "aviso": "O servidor está reiniciando com o database novo. Entre com a conta MASTER em alguns segundos.",
            }))
        }
    }
}

/// O motor só lê e grava o que a conta dele alcança. No Windows, a conta do serviço só tem a
/// pasta de dados do servidor (dar acesso a outra pasta pede um administrador: use o painel do
/// computador do servidor).
fn exigir_pasta_do_servidor(raiz: &Path) -> Result<(), Box<dyn Error + Send + Sync>> {
    let dados = config::dados()?.canonicalize().map(config::caminho_comum)?;
    if !raiz.starts_with(dados) {
        return Err(erro(format!(
            "Pelo navegador, o database precisa ficar dentro de {}. Para outra pasta, use o painel do Baiacu NFS-e Server no computador do servidor.",
            config::dados()?.display()
        )));
    }
    Ok(())
}

/// O caminho do painel pedido é outro que o em vigor (depois de acertar as barras).
fn caminho_painel_mudou(configuracao: &Config, pedido: &str) -> bool {
    config::normalizar_caminho(pedido) != configuracao.painel_web().caminho
}

fn mudar_painel_web(ativo: bool, endereco: &str, porta: u16, caminho: Option<&str>, terminal: bool) -> Resultado {
    if !ativo && !terminal {
        return Err(erro("Desligue o Painel Servidor pelo painel local ou pelo terminal do servidor."));
    }
    let mut configuracao = Config::ler()?;
    if !terminal && caminho.is_some_and(|pedido| caminho_painel_mudou(&configuracao, pedido)) {
        // Quem está no navegador perderia a página: o caminho do painel muda pelo painel local ou
        // pelo terminal.
        return Err(erro("Mude o caminho do Painel Servidor pelo painel local ou pelo terminal do servidor."));
    }
    configuracao.definir_painel_web(ativo, endereco, porta, caminho)?;
    Ok(json!({
        "painel_web": configuracao.painel_web(),
        "aviso": "O servidor está reiniciando. Confira o endereço de acesso e tente de novo em alguns segundos.",
    }))
}

/// O mesmo `estado` da ponte, a partir do motor em execução.
fn estado(motor: &Motor, logado: Option<Value>, desde: u64) -> Value {
    let configuracao = Config::ler().unwrap_or_default();
    let dados = config::dados().ok();
    let mut resposta = json!({
        "versao": nucleo::atualizacao::VERSAO,
        "logado": logado,
        "configurado": configuracao.raiz.is_some(),
        "database": configuracao.raiz.as_ref().map(|raiz| raiz.join("database")),
        "pasta_padrao": dados,
        "pasta_padrao_livre": dados.as_deref().is_none_or(|d| !config::existe_database(d)),
        "porta": configuracao.porta,
        "painel_web": configuracao.painel_web(),
        "cliente_web": configuracao.cliente_web(),
        "baiacu_web_instalado": config::pasta_baiacu_web().is_some_and(|p| p.join("index.html").is_file()),
        "logs": config::logs().ok(),
        "logs_painel": config::logs_painel().ok(),
        "nivel_log": nucleo::registro::nivel().chave(),
        "servico": "em_execucao",
        "web": true,
        "plataforma": if cfg!(windows) { "windows" } else { "linux" },
    });
    #[cfg(not(windows))]
    {
        resposta["atualizacao"] = super::aviso_atualizacao::ultima().unwrap_or(Value::Null);
    }
    match motor.tentar(&json!({"acao": "listar", "desde": desde})) {
        Some(servidor) => match servidor.get("ok").and_then(Value::as_object) {
            Some(dados) => {
                let restrito = logado.is_none() && configuracao.raiz.is_some();
                for (chave, valor) in dados {
                    if restrito && !matches!(chave.as_str(), "situacao" | "porta" | "database_ok") {
                        continue;
                    }
                    resposta[chave] = valor.clone();
                }
            }
            None => resposta["aviso"] = servidor["erro"].clone(),
        },
        // Uma operação demorada em andamento: só a situação, sem a lista.
        None => resposta["situacao"] = motor.situacao(),
    }
    resposta
}

#[cfg(test)]
mod testes {
    use super::*;

    fn rotas(painel: (&str, bool), baiacu: (&str, bool)) -> Rotas {
        Rotas::new(
            PainelWeb { ativo: painel.1, caminho: painel.0.to_owned(), ..PainelWeb::default() },
            ClienteWeb { ativo: baiacu.1, caminho: baiacu.0.to_owned(), ..ClienteWeb::default() },
        )
    }

    fn onde(rotas: &Rotas, caminho: &str) -> String {
        match rotas.destino(caminho) {
            Destino::Painel(resto) => format!("painel {resto}"),
            Destino::Baiacu(resto) => format!("baiacu {resto}"),
            Destino::Redirecionar(para) => format!("301 {para}"),
            Destino::Desligado => "404".to_owned(),
        }
    }

    #[test]
    fn painel_na_raiz_e_baiacu_em_caminho() {
        let r = rotas(("/", true), ("/baiacu/", true));
        assert_eq!(onde(&r, "/"), "painel /");
        assert_eq!(onde(&r, "/ws"), "painel /ws");
        assert_eq!(onde(&r, "/baixar/abc"), "painel /baixar/abc");
        assert_eq!(onde(&r, "/baiacu/"), "baiacu /");
        assert_eq!(onde(&r, "/baiacu/ws"), "baiacu /ws");
        assert_eq!(onde(&r, "/baiacu/main.dart.js"), "baiacu /main.dart.js");
        assert_eq!(onde(&r, "/baiacu"), "301 /baiacu/");
        // Outro nome que só começa igual é do painel (da raiz).
        assert_eq!(onde(&r, "/baiacux/"), "painel /baiacux/");
    }

    #[test]
    fn baiacu_na_raiz_e_painel_em_caminho() {
        let r = rotas(("/admin/", true), ("/", true));
        assert_eq!(onde(&r, "/"), "baiacu /");
        assert_eq!(onde(&r, "/ws"), "baiacu /ws");
        assert_eq!(onde(&r, "/admin/"), "painel /");
        assert_eq!(onde(&r, "/admin/ws"), "painel /ws");
        assert_eq!(onde(&r, "/admin"), "301 /admin/");
    }

    #[test]
    fn parte_desligada_nao_responde() {
        let so_baiacu = rotas(("/", false), ("/baiacu/", true));
        assert_eq!(onde(&so_baiacu, "/"), "404");
        assert_eq!(onde(&so_baiacu, "/ws"), "404");
        assert_eq!(onde(&so_baiacu, "/baiacu/"), "baiacu /");
        let so_painel = rotas(("/", true), ("/baiacu/", false));
        assert_eq!(onde(&so_painel, "/baiacu/"), "404");
        assert_eq!(onde(&so_painel, "/baiacu"), "404");
        assert_eq!(onde(&so_painel, "/baiacu/ws"), "404");
        assert_eq!(onde(&so_painel, "/"), "painel /");
        let dois_caminhos = rotas(("/admin/", true), ("/baiacu/", true));
        assert_eq!(onde(&dois_caminhos, "/"), "404");
        assert_eq!(onde(&dois_caminhos, "/outro/"), "404");
    }

    #[test]
    fn links_com_o_caminho() {
        assert_eq!(link_painel("", 8444, "/"), "https://localhost:8444/");
        assert_eq!(link_painel(" nfse.exemplo.com.br ", 443, "/baiacu/"), "https://nfse.exemplo.com.br:443/baiacu/");
    }

    #[test]
    fn aba_vem_da_consulta_do_websocket() {
        let pedido = |alvo: &str| {
            let texto = format!("GET {alvo} HTTP/1.1\r\nHost: x\r\n\r\n");
            let mut canal = texto.as_bytes();
            let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
            rt.block_on(ler_cabecalho(&mut canal)).unwrap().unwrap().0
        };
        let aba = "0123456789abcdef0123456789ABCDEF";
        let p = pedido(&format!("/baiacu/ws?aba={aba}"));
        assert_eq!(p.caminho, "/baiacu/ws");
        assert_eq!(aba_do_pedido(&p).as_deref(), Some("0123456789abcdef0123456789abcdef"));
        assert_eq!(aba_do_pedido(&pedido(&format!("/ws?x=1&aba={aba}#fim"))).as_deref(), Some("0123456789abcdef0123456789abcdef"));
        // Sem aba, curta, longa ou com outro caractere: a ponte sorteia uma.
        for alvo in ["/ws", "/ws?aba=", "/ws?aba=abc", "/ws?aba=0123456789abcdef0123456789abcdef00", "/ws?aba=0123456789abcdef0123456789abcdeg"] {
            let p = pedido(alvo);
            assert_eq!(p.caminho, "/ws", "{alvo}");
            assert_eq!(aba_do_pedido(&p), None, "{alvo}");
        }
    }

    fn pedido_de(texto: &str) -> Pedido {
        let mut canal = texto.as_bytes();
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(ler_cabecalho(&mut canal)).unwrap().unwrap().0
    }

    #[test]
    fn faixas_do_range() {
        let f = |v: &str| faixa_pedida(Some(v), 1000);
        assert_eq!(faixa_pedida(None, 1000), Faixa::Inteiro);
        assert_eq!(f("bytes=0-"), Faixa::Parte(0, 1000));
        assert_eq!(f("bytes=500-"), Faixa::Parte(500, 1000));
        assert_eq!(f("bytes=10-19"), Faixa::Parte(10, 20));
        assert_eq!(f("bytes=990-5000"), Faixa::Parte(990, 1000));
        assert_eq!(f("bytes=-100"), Faixa::Parte(900, 1000));
        assert_eq!(f("bytes=-5000"), Faixa::Parte(0, 1000));
        assert_eq!(f("bytes=1000-"), Faixa::Fora);
        assert_eq!(f("bytes=-0"), Faixa::Fora);
        // Várias faixas, inválida ou de trás para a frente: o arquivo inteiro.
        assert_eq!(f("bytes=0-1,5-6"), Faixa::Inteiro);
        assert_eq!(f("bytes=a-b"), Faixa::Inteiro);
        assert_eq!(f("bytes=20-10"), Faixa::Inteiro);
        assert_eq!(f("itens=0-1"), Faixa::Inteiro);
    }

    #[test]
    fn nome_do_download_com_acentos() {
        assert_eq!(
            disposicao("Relatório nº 1.zip"),
            "attachment; filename=\"Relat_rio n_ 1.zip\"; filename*=UTF-8''Relat%C3%B3rio%20n%C2%BA%201.zip"
        );
        assert_eq!(disposicao("a\"b;c.zip"), "attachment; filename=\"a_b_c.zip\"; filename*=UTF-8''a%22b%3Bc.zip");
        assert_eq!(dispositivo_do_cookie("ab").len(), 32);
    }

    /// Status, cabeçalhos e corpo de uma resposta gravada.
    fn resposta(bruto: &[u8]) -> (u16, String, Vec<u8>) {
        let fim = bruto.windows(4).position(|j| j == b"\r\n\r\n").unwrap();
        let cabecalho = String::from_utf8(bruto[..fim].to_vec()).unwrap();
        let status = cabecalho.split(' ').nth(1).unwrap().parse().unwrap();
        (status, cabecalho, bruto[fim + 4..].to_vec())
    }

    fn baixar_com(ficha: &str, cabecalhos: &str, pode: impl FnOnce(&Dono) -> bool) -> (u16, String, Vec<u8>) {
        let pedido = pedido_de(&format!("GET /baixar/{ficha} HTTP/1.1\r\nHost: x\r\n{cabecalhos}\r\n"));
        let mut saida = Vec::new();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(baixar(&mut saida, ficha, &pedido, Ipv4Addr::LOCALHOST.into(), pode)).unwrap();
        resposta(&saida)
    }

    #[test]
    fn download_retoma_de_onde_parou() {
        let pasta = tempfile::tempdir().unwrap();
        let original: Vec<u8> = (0..700_000u32).map(|i| (i % 253) as u8).collect();
        let arquivo = pasta.path().join("notas.zip");
        std::fs::write(&arquivo, &original).unwrap();
        let dono = Dono::Sessao { sessao: 9, dispositivo: dispositivo_do_cookie("c0ffee") };
        let ficha = transferencias::criar(&arquivo, "nfse_março.zip", dono.clone()).unwrap();
        assert_eq!(ficha.tamanho, 700_000);
        let deste = |d: &Dono| *d == dono;
        // Inteiro.
        let (status, cab, corpo) = baixar_com(&ficha.ficha, "", deste);
        assert_eq!(status, 200);
        assert!(cab.contains("Accept-Ranges: bytes"), "{cab}");
        assert!(cab.contains("Content-Length: 700000"), "{cab}");
        assert!(cab.contains("filename*=UTF-8''nfse_mar%C3%A7o.zip"), "{cab}");
        assert_eq!(corpo, original);
        let etiqueta = cab.lines().find_map(|l| l.strip_prefix("ETag: ")).unwrap().to_owned();
        // A ficha continua depois do download (a retomada e um novo download funcionam).
        let (status, cab, corpo) = baixar_com(&ficha.ficha, &format!("Range: bytes=300000-\r\nIf-Range: {etiqueta}\r\n"), deste);
        assert_eq!(status, 206);
        assert!(cab.contains("Content-Range: bytes 300000-699999/700000"), "{cab}");
        assert_eq!(corpo, original[300_000..]);
        // Etiqueta de outro arquivo: vai o arquivo inteiro.
        let (status, _, corpo) = baixar_com(&ficha.ficha, "Range: bytes=300000-\r\nIf-Range: \"outro\"\r\n", deste);
        assert_eq!((status, corpo.len()), (200, 700_000));
        let (status, _, _) = baixar_com(&ficha.ficha, "Range: bytes=700000-\r\n", deste);
        assert_eq!(status, 416);
        // Outro navegador e o painel não baixam.
        let (status, _, _) = baixar_com(&ficha.ficha, "", |d: &Dono| matches!(d, Dono::Sessao { dispositivo, .. } if *dispositivo == dispositivo_do_cookie("outro")));
        assert_eq!(status, 404);
        let (status, _, _) = baixar_com(&ficha.ficha, "", |d: &Dono| *d == Dono::Painel);
        assert_eq!(status, 404);
        // Quem pediu cancelou: acabou.
        assert!(transferencias::encerrar(&ficha.ficha, &dono, "cancelada"));
        let (status, _, _) = baixar_com(&ficha.ficha, "", deste);
        assert_eq!(status, 404);
    }

    #[test]
    fn envio_continua_depois_de_uma_queda() {
        let ficha = transferencias::criar_envio(10).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let mandar = |inicio: u64, tamanho: usize, corpo: &[u8]| {
            let pedido = pedido_de(&format!(
                "POST /enviar/{ficha}?inicio={inicio} HTTP/1.1\r\nHost: x\r\nContent-Length: {tamanho}\r\n\r\n"
            ));
            let mut canal = tokio::io::join(corpo, Vec::new());
            let ok = rt.block_on(enviar(&mut canal, &ficha, &pedido, Vec::new())).is_ok();
            let (_, saida) = canal.into_inner();
            (ok, if saida.is_empty() { 0 } else { resposta(&saida).0 })
        };
        // Caiu depois de 3 dos 6 bytes do pedaço: os 3 ficam.
        assert_eq!(mandar(0, 6, b"abc"), (false, 0));
        assert_eq!(transferencias::situacao_envio(&ficha), Some((3, 10)));
        // Incompleto: não restaura.
        assert!(transferencias::envio_pronto(&ficha).is_none());
        // Mandar de novo do começo: 409 (o painel continua de onde chegou).
        assert_eq!(mandar(0, 6, b"abcdef"), (true, 409));
        assert_eq!(mandar(3, 7, b"defghij"), (true, 200));
        let pronto = transferencias::envio_pronto(&ficha).unwrap();
        assert_eq!(std::fs::read(&pronto.caminho).unwrap(), b"abcdefghij");
        // Em restauração: ninguém mais pega nem grava.
        assert!(transferencias::envio_pronto(&ficha).is_none());
        assert_eq!(mandar(10, 1, b"x"), (true, 409));
        // A restauração falhou (senha mestra errada): o arquivo fica para tentar de novo.
        drop(pronto);
        let pronto = transferencias::envio_pronto(&ficha).unwrap();
        let caminho = pronto.caminho.clone();
        // Deu certo: o arquivo sai.
        pronto.concluir();
        assert!(!caminho.exists());
        assert_eq!(transferencias::situacao_envio(&ficha), None);
    }
}
