//! Conferência da data e da hora do computador que monta a nota. A DPS leva a data de emissão
//! (dhEmi) e, sem outra escolha, a competência do relógio desse computador: adiantado, a SEFIN
//! recusa (E0008/E0015); atrasado, a nota sai com a data errada sem ninguém perceber.
//!
//! Aqui só se confere e informa. O relógio do computador e as datas da nota nunca são mudados.
//!
//! A hora certa vem do NTP.br (a hora oficial do Brasil, por UDP) e, se a rede não deixar, do
//! cabeçalho `Date` de sites do governo. O HTTP sem TLS entra antes do HTTPS de propósito: com o
//! relógio muito errado, todo certificado TLS parece vencido. Nenhum pedido leva dado do usuário.
//! No Modo Cliente e no navegador, quem confere é o servidor, porque a nota é montada nele.
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset, Local};
use serde_json::{Value, json};

use crate::erro::{Erro, Res};
use crate::registro;

const LOG: &str = "relogio";
const IDENTIFICACAO: &str = crate::config_dps::EMISSOR;
const ESPERA_NTP: Duration = Duration::from_secs(2);
const ESPERA_HTTP: Duration = Duration::from_secs(3);
/// Diferença (ms) a partir da qual o relógio está errado.
pub const LIMITE_MS: i64 = 60_000;
/// Duas fontes concordam quando a diferença entre elas (ms) não passa disto.
const CONCORDAM_MS: i64 = 30_000;
/// Uma hora certa achada há pouco serve para outro pedido (vários operadores no servidor).
const VALE: Duration = Duration::from_secs(10 * 60);
/// Com o relógio errado, a hora guardada só vale para pedidos quase juntos.
const VALE_ERRADO: Duration = Duration::from_secs(20);
/// Segundos de 01/01/1900 (NTP) a 01/01/1970 (Unix).
const DE_1900_A_1970: i64 = 2_208_988_800;

/// Uma consulta: a hora certa, em milissegundos desde 1970, no instante em que ela volta.
pub type Consulta = Box<dyn Fn() -> Res<i64> + Send + Sync>;

/// De onde vem a hora: o nome que vai para a tela e para o log, e a consulta.
pub struct Fonte {
    pub nome: String,
    /// Sozinha, pode dizer que o relógio está errado. Um site não pode: em 19/12/2026 o
    /// `www.gov.br` devolveu uma resposta guardada, com a data de 80 s antes e sem dizer a idade.
    pub basta: bool,
    pub consulta: Consulta,
}

impl Fonte {
    pub fn nova(nome: impl Into<String>, basta: bool, consulta: impl Fn() -> Res<i64> + Send + Sync + 'static) -> Fonte {
        Fonte { nome: nome.into(), basta, consulta: Box::new(consulta) }
    }
}

fn fontes() -> Vec<Fonte> {
    let mut lista = Vec::new();
    for servidor in ["a.st1.ntp.br", "a.ntp.br", "b.ntp.br"] {
        lista.push(Fonte::nova(format!("NTP.br ({servidor})"), true, move || ntp(&format!("{servidor}:123"))));
    }
    for servidor in ["www.gov.br", "www.receita.fazenda.gov.br"] {
        lista.push(Fonte::nova(servidor, false, move || http(&format!("{servidor}:80"), servidor)));
    }
    // Rede que só sai por proxy: o endereço do proxy vem do ambiente, como nas outras consultas.
    for (nome, url) in [
        ("www.nfse.gov.br (HTTPS)", "https://www.nfse.gov.br/favicon.ico"),
        ("www.gov.br (HTTPS)", "https://www.gov.br/robots.txt"),
    ] {
        lista.push(Fonte::nova(nome, false, move || https(url)));
    }
    lista
}

fn falha(motivo: impl Into<String>) -> Erro {
    Erro::novo("ConnectionError", motivo)
}

/// Os endereços do servidor, com os IPv4 na frente (redes com IPv6 anunciado e sem rota).
fn enderecos(servidor: &str) -> Res<Vec<SocketAddr>> {
    let mut lista: Vec<SocketAddr> = servidor.to_socket_addrs().map_err(|e| falha(e.to_string()))?.collect();
    lista.sort_by_key(|e| e.is_ipv6());
    lista.truncate(2);
    if lista.is_empty() { Err(falha("endereço não encontrado")) } else { Ok(lista) }
}

/// Hora NTP (segundos desde 1900 em 32 bits e fração em 32 bits) em milissegundos desde 1970.
/// O contador dá a volta em 07/02/2036: com o primeiro bit em zero, já é a volta seguinte.
fn ms_do_ntp(campo: &[u8]) -> i64 {
    let parte = |i: usize| u32::from_be_bytes([campo[i], campo[i + 1], campo[i + 2], campo[i + 3]]);
    let mut segundos = i64::from(parte(0));
    if segundos < 1 << 31 {
        segundos += 1 << 32;
    }
    (segundos - DE_1900_A_1970) * 1000 + ((i64::from(parte(4)) * 1000) >> 32)
}

/// Pergunta a hora a um servidor NTP ("nome:porta").
pub fn ntp(servidor: &str) -> Res<i64> {
    let mut ultimo = falha("sem resposta");
    for endereco in enderecos(servidor)? {
        match ntp_em(endereco) {
            Ok(hora) => return Ok(hora),
            Err(e) => ultimo = e,
        }
    }
    Err(ultimo)
}

fn ntp_em(endereco: SocketAddr) -> Res<i64> {
    let erro = |e: std::io::Error| falha(e.to_string());
    let soquete = UdpSocket::bind(if endereco.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }).map_err(erro)?;
    soquete.set_read_timeout(Some(ESPERA_NTP)).map_err(erro)?;
    soquete.connect(endereco).map_err(erro)?;
    // Versão 4, modo cliente. No lugar da nossa hora vai um número sorteado: a resposta tem de
    // repeti-lo, e a hora (errada ou não) deste computador não sai daqui.
    let mut pedido = [0u8; 48];
    pedido[0] = 0x23;
    getrandom::fill(&mut pedido[40..48]).map_err(|e| falha(e.to_string()))?;
    let inicio = Instant::now();
    soquete.send(&pedido).map_err(erro)?;
    let mut resposta = [0u8; 512];
    let tamanho = loop {
        let tamanho = soquete.recv(&mut resposta).map_err(erro)?;
        if tamanho >= 48 && resposta[24..32] == pedido[40..48] {
            break tamanho;
        }
        if inicio.elapsed() > ESPERA_NTP {
            return Err(falha("resposta que não é deste pedido"));
        }
    };
    let ida_e_volta = inicio.elapsed().as_millis() as i64;
    let r = &resposta[..tamanho];
    // Servidor sem hora confiável: fora de sincronia (3), outro modo ou estrato 0 e acima de 15.
    if r[0] >> 6 == 3 || r[0] & 7 != 4 || !(1..=15).contains(&r[1]) || r[40..48] == [0; 8] {
        return Err(falha("o servidor está sem a hora certa"));
    }
    let (recebeu, respondeu) = (ms_do_ntp(&r[32..40]), ms_do_ntp(&r[40..48]));
    let no_servidor = (respondeu - recebeu).clamp(0, ida_e_volta);
    Ok(respondeu + (ida_e_volta - no_servidor) / 2)
}

/// A hora do cabeçalho `Date` (em segundos) de uma resposta HTTP. `Age` é há quanto tempo um
/// cache guarda a resposta.
fn hora_do_cabecalho(data: &str, idade: Option<&str>) -> Res<i64> {
    let data = DateTime::parse_from_rfc2822(data.trim()).map_err(|_| falha("resposta sem data válida"))?;
    let idade = idade.and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0).max(0);
    // O cabeçalho corta os milissegundos: em média, meio segundo.
    Ok((data.timestamp() + idade) * 1000 + 500)
}

/// Pede só os cabeçalhos a um site, sem TLS ("nome:80").
pub fn http(servidor: &str, nome: &str) -> Res<i64> {
    let erro = |e: std::io::Error| falha(e.to_string());
    let endereco = enderecos(servidor)?[0];
    let mut conexao = TcpStream::connect_timeout(&endereco, ESPERA_HTTP).map_err(erro)?;
    conexao.set_read_timeout(Some(ESPERA_HTTP)).map_err(erro)?;
    conexao.set_write_timeout(Some(ESPERA_HTTP)).map_err(erro)?;
    let inicio = Instant::now();
    // Montado antes: o pedido sai inteiro, e não um pacote para cada pedaço.
    let pedido = format!("HEAD /?{} HTTP/1.1\r\nHost: {nome}\r\nUser-Agent: {IDENTIFICACAO}\r\nConnection: close\r\n\r\n", sem_cache()?);
    conexao.write_all(pedido.as_bytes()).map_err(erro)?;
    let mut lido = Vec::new();
    let mut parte = [0u8; 2048];
    while !lido.windows(4).any(|w| w == b"\r\n\r\n") && lido.len() < 32 << 10 && inicio.elapsed() < ESPERA_HTTP {
        match conexao.read(&mut parte).map_err(erro)? {
            0 => break,
            n => lido.extend_from_slice(&parte[..n]),
        }
    }
    let ida_e_volta = inicio.elapsed().as_millis() as i64;
    let texto = String::from_utf8_lossy(&lido);
    let campo = |nome: &str| {
        texto.lines().skip(1).take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(nome)).map(|(_, v)| v.trim().to_string())
    };
    let data = campo("date").ok_or_else(|| falha("resposta sem data"))?;
    Ok(hora_do_cabecalho(&data, campo("age").as_deref())? + ida_e_volta / 2)
}

/// Um número sorteado no endereço: o site não responde com uma página guardada (e a data dela).
fn sem_cache() -> Res<u32> {
    getrandom::u32().map_err(|e| falha(e.to_string()))
}

fn https(url: &str) -> Res<i64> {
    let sessao = crate::rede::Sessao::nova(None, crate::rede::Tempo::igual(4.0), IDENTIFICACAO, false)?;
    let resposta = sessao.get_ate(&format!("{url}?{}", sem_cache()?), &[("Cache-Control", "no-cache")], 64 << 10)?;
    hora_do_cabecalho(resposta.cabecalho("date").ok_or_else(|| falha("resposta sem data"))?, resposta.cabecalho("age"))
}

/// A hora certa achada e o instante (relógio interno, que não muda com o ajuste da hora).
#[derive(Clone)]
struct Certa {
    ms: i64,
    em: Instant,
    fonte: String,
}

impl Certa {
    fn agora(&self) -> i64 {
        self.ms + self.em.elapsed().as_millis() as i64
    }
}

/// Pergunta às fontes em ordem. Se a primeira resposta diz que o relógio está certo, ela basta;
/// se diz que está errado, outra fonte precisa concordar, para uma resposta ruim não acusar um
/// relógio certo. Uma resposta só (as outras fora do ar) vale se for do NTP; respostas que não
/// concordam, não.
fn achar(agora: &dyn Fn() -> DateTime<FixedOffset>, fontes: &[Fonte]) -> Result<Certa, String> {
    let mut achadas: Vec<Certa> = Vec::new();
    let mut falhas = Vec::new();
    for fonte in fontes {
        match (fonte.consulta)() {
            Ok(ms) => {
                let nova = Certa { ms, em: Instant::now(), fonte: fonte.nome.clone() };
                let diferenca = agora().timestamp_millis() - nova.agora();
                if diferenca.abs() < LIMITE_MS || achadas.iter().any(|c| (c.agora() - nova.agora()).abs() <= CONCORDAM_MS) {
                    return Ok(nova);
                }
                achadas.push(nova);
            }
            Err(e) => falhas.push(format!("{}: {}", fonte.nome, e.msg)),
        }
    }
    match achadas.len() {
        1 if fontes.iter().any(|f| f.basta && f.nome == achadas[0].fonte) => Ok(achadas.remove(0)),
        1 => Err(format!("só {} respondeu, e outra fonte precisa confirmar", achadas[0].fonte)),
        0 => Err(falhas.join("; ")),
        n => Err(format!("{n} fontes responderam horas diferentes")),
    }
}

/// "3 d 2 h", "1 h 20 min", "2 min", "0,3 s".
fn duracao(ms: i64) -> String {
    let s = ms.abs() / 1000;
    let junta = |a: i64, ua: &str, b: i64, ub: &str| if b > 0 { format!("{a} {ua} {b} {ub}") } else { format!("{a} {ua}") };
    match s {
        0..60 => format!("{:.1} s", ms.abs() as f64 / 1000.0).replace('.', ","),
        60..3600 => format!("{} min", s / 60),
        3600..86_400 => junta(s / 3600, "h", s % 3600 / 60, "min"),
        _ => junta(s / 86_400, "d", s % 86_400 / 3600, "h"),
    }
}

/// A conferência com o relógio e as fontes dados (os testes trocam os dois).
///
/// Devolve `agora` e `certa` (ms desde 1970, no instante da resposta; `certa` nula sem internet
/// ou sem acordo), o `fuso` do computador em minutos, a `fonte` e quanto a consulta `levou_ms`,
/// para quem está longe descontar a demora da rede.
pub fn conferir_com(agora: &dyn Fn() -> DateTime<FixedOffset>, fontes: &[Fonte]) -> Value {
    conferir_guardando(agora, fontes, &Mutex::new(None))
}

fn conferir_guardando(agora: &dyn Fn() -> DateTime<FixedOffset>, fontes: &[Fonte], guardada: &Mutex<Option<Certa>>) -> Value {
    let inicio = Instant::now();
    // Segurar a trava junta os pedidos simultâneos (vários operadores) numa consulta só.
    let mut guardada = guardada.lock().unwrap_or_else(|e| e.into_inner());
    let serve = guardada.as_ref().filter(|c| {
        let errado = (agora().timestamp_millis() - c.agora()).abs() >= LIMITE_MS;
        c.em.elapsed() < if errado { VALE_ERRADO } else { VALE }
    }).cloned();
    let nova = serve.is_none();
    let certa = match serve {
        Some(c) => Some(c),
        None => match achar(agora, fontes) {
            Ok(c) => Some(c),
            Err(motivo) => {
                registro::aviso(LOG, &format!("Não deu para conferir a data e a hora: {motivo}."));
                None
            }
        },
    };
    *guardada = certa.clone();
    drop(guardada);
    let aqui = agora();
    let fuso = aqui.offset().local_minus_utc() / 60;
    let certa_ms = certa.as_ref().map(Certa::agora);
    if let (true, Some(c), Some(ms)) = (nova, &certa, certa_ms) {
        let diferenca = aqui.timestamp_millis() - ms;
        let sentido = if diferenca > 0 { "adiantado" } else { "atrasado" };
        let texto = format!("{} {sentido}, por {} (fuso {})", duracao(diferenca), c.fonte, aqui.offset());
        if diferenca.abs() >= LIMITE_MS {
            registro::aviso(LOG, &format!("Relógio do computador ERRADO: {texto}."));
        } else {
            registro::info(LOG, &format!("Data e hora conferidas: {texto}."));
        }
    }
    json!({
        "agora": aqui.timestamp_millis(),
        "fuso": fuso,
        "certa": certa_ms,
        "fonte": certa.map(|c| c.fonte),
        "levou_ms": inicio.elapsed().as_millis() as i64,
    })
}

static GUARDADA: Mutex<Option<Certa>> = Mutex::new(None);

/// `relogio.conferir`
pub fn conferir() -> Value {
    conferir_guardando(&|| Local::now().fixed_offset(), &fontes(), &GUARDADA)
}

#[cfg(test)]
mod testes {
    use super::*;

    const CERTA: i64 = 1_797_674_400_000; // 19/12/2026 07:00 em Brasília

    fn ntp_de(ms: i64) -> [u8; 8] {
        let segundos = (ms.div_euclid(1000) + DE_1900_A_1970) as u32; // corta na volta de 2036
        let fracao = ((ms.rem_euclid(1000) << 32) / 1000) as u32;
        let mut campo = [0; 8];
        campo[..4].copy_from_slice(&segundos.to_be_bytes());
        campo[4..].copy_from_slice(&fracao.to_be_bytes());
        campo
    }

    /// Um servidor NTP de mentira que responde um pedido com o pacote que `montar` alterar.
    fn servidor_ntp(montar: impl Fn(&mut [u8; 48]) + Send + 'static) -> String {
        let soquete = UdpSocket::bind("127.0.0.1:0").unwrap();
        let endereco = soquete.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let mut pedido = [0u8; 48];
            let (n, de) = soquete.recv_from(&mut pedido).unwrap();
            assert_eq!((n, pedido[0]), (48, 0x23));
            let mut r = [0u8; 48];
            (r[0], r[1]) = (0x24, 1);
            r[24..32].copy_from_slice(&pedido[40..48]);
            r[32..40].copy_from_slice(&ntp_de(CERTA));
            r[40..48].copy_from_slice(&ntp_de(CERTA));
            montar(&mut r);
            soquete.send_to(&r, de).unwrap();
        });
        endereco
    }

    #[test]
    fn hora_pelo_ntp() {
        let hora = ntp(&servidor_ntp(|_| {})).unwrap();
        assert!((hora - CERTA).abs() < 500, "{}", hora - CERTA);
        // Sem sincronia, estrato 0 (recusa do servidor) e sem hora: não servem.
        assert!(ntp(&servidor_ntp(|r| r[0] = 0xE4)).is_err());
        assert!(ntp(&servidor_ntp(|r| r[1] = 0)).is_err());
        assert!(ntp(&servidor_ntp(|r| r[40..48].fill(0))).is_err());
        // Resposta que não repete o número do pedido: ignorada até o prazo acabar.
        assert!(ntp(&servidor_ntp(|r| r[24] ^= 0xFF)).is_err());
    }

    #[test]
    fn contador_do_ntp_depois_de_2036() {
        for ms in [CERTA, CERTA + 999, 2_085_978_495_000, 2_085_978_496_000, 2_240_000_000_123] {
            assert!((ms_do_ntp(&ntp_de(ms)) - ms).abs() <= 1, "{ms}");
        }
    }

    #[test]
    fn hora_pelo_cabecalho_http() {
        let responder = |texto: &'static str| {
            let escuta = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let endereco = escuta.local_addr().unwrap().to_string();
            std::thread::spawn(move || {
                let (mut c, _) = escuta.accept().unwrap();
                let mut lido = [0u8; 1024];
                let n = c.read(&mut lido).unwrap();
                assert!(lido[..n].starts_with(b"HEAD /?") && String::from_utf8_lossy(&lido[..n]).contains(" HTTP/1.1\r\nHost: exemplo\r\n"));
                c.write_all(texto.as_bytes()).unwrap();
            });
            endereco
        };
        let certa = |e: &str| http(e, "exemplo").map(|ms| (ms - CERTA).abs() < 1500);
        assert_eq!(certa(&responder("HTTP/1.1 302 Found\r\nDate: Sat, 19 Dec 2026 10:00:00 GMT\r\n\r\n")).ok(), Some(true));
        assert_eq!(certa(&responder("HTTP/1.1 200 OK\r\nAge: 60\r\ndate: Sat, 19 Dec 2026 09:59:00 GMT\r\n\r\n")).ok(), Some(true));
        assert!(http(&responder("HTTP/1.1 200 OK\r\nServer: x\r\n\r\n"), "exemplo").is_err());
        assert!(http(&responder("HTTP/1.1 200 OK\r\nDate: ontem\r\n\r\n"), "exemplo").is_err());
    }

    fn relogio(diferenca_ms: i64, fuso_h: i32) -> impl Fn() -> DateTime<FixedOffset> {
        let inicio = Instant::now();
        move || {
            let ms = CERTA + diferenca_ms + inicio.elapsed().as_millis() as i64;
            DateTime::from_timestamp_millis(ms).unwrap().with_timezone(&FixedOffset::east_opt(fuso_h * 3600).unwrap())
        }
    }

    fn fonte(nome: &str, diferenca_ms: Option<i64>) -> Fonte {
        let inicio = Instant::now();
        Fonte::nova(nome, !nome.starts_with("site"), move || match diferenca_ms {
            Some(d) => Ok(CERTA + d + inicio.elapsed().as_millis() as i64),
            None => Err(falha("fora do ar")),
        })
    }

    fn diferenca(r: &Value) -> Option<i64> {
        Some(((r["agora"].as_i64()? - r["certa"].as_i64()?) as f64 / 1000.0).round() as i64)
    }

    #[test]
    fn relogio_certo_adiantado_atrasado_e_sem_internet() {
        let hora = 3_600_000;
        // Certo: a primeira resposta basta.
        let r = conferir_com(&relogio(300, -3), &[fonte("a", Some(0)), fonte("b", Some(9 * hora))]);
        assert_eq!((diferenca(&r), r["fonte"].as_str(), r["fuso"].as_i64()), (Some(0), Some("a"), Some(-180)), "{r}");
        // Errado: a segunda fonte confirma.
        let r = conferir_com(&relogio(-26 * hora, -3), &[fonte("a", Some(0)), fonte("fora", None), fonte("b", Some(400))]);
        assert_eq!((diferenca(&r), r["fonte"].as_str()), (Some(-26 * 3600), Some("b")), "{r}");
        let r = conferir_com(&relogio(5 * 60_000, 0), &[fonte("a", Some(0)), fonte("b", Some(0))]);
        assert_eq!((diferenca(&r), r["fuso"].as_i64()), (Some(300), Some(0)), "{r}");
        // A primeira fonte está errada e a segunda diz que o relógio está certo.
        let r = conferir_com(&relogio(0, -3), &[fonte("a", Some(9 * hora)), fonte("b", Some(0))]);
        assert_eq!((diferenca(&r), r["fonte"].as_str()), (Some(0), Some("b")), "{r}");
        // Só uma responde: vale. Duas que não concordam, com o relógio longe das duas: não vale.
        let r = conferir_com(&relogio(hora, -3), &[fonte("fora", None), fonte("b", Some(0))]);
        assert_eq!(diferenca(&r), Some(3600), "{r}");
        let r = conferir_com(&relogio(hora, -3), &[fonte("a", Some(0)), fonte("b", Some(9 * hora))]);
        assert_eq!((&r["certa"], &r["fonte"]), (&Value::Null, &Value::Null), "{r}");
        // Só um site responde: serve para dizer que está certo, e não para acusar.
        let so_o_site = |ms| conferir_com(&relogio(ms, -3), &[fonte("fora", None), fonte("site", Some(0))]);
        assert_eq!(diferenca(&so_o_site(0)), Some(0));
        assert!(so_o_site(-80_000)["certa"].is_null());
        // Sem internet: a hora do computador vai assim mesmo (a tela compara com a dela).
        let r = conferir_com(&relogio(0, -3), &[fonte("fora", None)]);
        assert!(r["certa"].is_null() && r["agora"].is_i64(), "{r}");
    }

    #[test]
    fn hora_guardada_acompanha_o_acerto_do_relogio() {
        let guardada = Mutex::new(None);
        let uma_vez = || [fonte("a", Some(0)), fonte("b", Some(0))];
        let r = conferir_guardando(&relogio(7_200_000, -3), &uma_vez(), &guardada);
        assert_eq!(diferenca(&r), Some(7200), "{r}");
        // Acertou a hora: a resposta guardada mostra isso, mesmo sem internet.
        let r = conferir_guardando(&relogio(0, -3), &[fonte("fora", None)], &guardada);
        assert_eq!(diferenca(&r), Some(0), "{r}");
        // Guardada velha com o relógio errado: pergunta de novo.
        let velha = Instant::now().checked_sub(VALE_ERRADO + Duration::from_secs(1)).unwrap();
        *guardada.lock().unwrap() = Some(Certa { ms: CERTA - 9_000_000, em: velha, fonte: "velha".into() });
        let r = conferir_guardando(&relogio(0, -3), &uma_vez(), &guardada);
        assert_eq!((diferenca(&r), r["fonte"].as_str()), (Some(0), Some("a")), "{r}");
    }

    #[test]
    fn duracao_por_extenso() {
        for (ms, texto) in [(334, "0,3 s"), (-59_000, "59,0 s"), (60_000, "1 min"), (-4_800_000, "1 h 20 min"), (7_200_000, "2 h"), (93_600_000, "1 d 2 h")] {
            assert_eq!(duracao(ms), texto);
        }
    }

    /// Com internet: `cargo test --lib relogio -- --ignored`.
    #[test]
    #[ignore]
    fn fontes_de_verdade() {
        for fonte in fontes().iter().chain(&fontes()) {
            match (fonte.consulta)() {
                Ok(ms) => println!("{}: {:+} ms", fonte.nome, Local::now().timestamp_millis() - ms),
                Err(e) => println!("{}: {}", fonte.nome, e.msg),
            }
        }
        println!("{}", conferir());
    }
}
