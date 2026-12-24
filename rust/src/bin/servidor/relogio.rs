//! O relógio do computador do servidor, para os três painéis (janela do Windows, navegador e terminal).
//! No Modo Cliente e no navegador a nota leva a data e a hora do servidor: quem cuida dele precisa ver aqui
//! o aviso que os operadores já veem no programa. A conferência é a do núcleo (`nucleo::relogio`); este
//! módulo só decide quando conferir e monta o texto. Nada muda o relógio.
use std::{
    sync::{Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, FixedOffset, Local};
use serde_json::{Value, json};

use nucleo::{registro, relogio};

/// Espera entre as conferências: relógio certo, errado e sem resposta da internet (as do programa).
const CERTO: Duration = Duration::from_secs(60 * 60);
const ERRADO: Duration = Duration::from_secs(5 * 60);
const SEM_RESPOSTA: Duration = Duration::from_secs(30 * 60);
/// De quanto em quanto tempo se olha se alguém mexeu na hora ou no fuso.
const OLHAR: Duration = Duration::from_secs(20);
/// A partir de quanto (ms) a hora foi mexida (ou o computador voltou da suspensão).
const MEXERAM_MS: i64 = 20_000;

static ATUAL: Mutex<Option<Value>> = Mutex::new(None);

/// O que os painéis mostram: `aviso` (a frase inteira, ou nulo), `resumo` (curto, para o terminal) e
/// `situacao` ("conferindo", "certo", "errado" ou "sem_resposta").
pub(super) fn atual() -> Value {
    ATUAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| json!({"situacao": "conferindo", "resumo": "ainda não conferido", "aviso": null}))
}

/// Os fusos do Brasil: de UTC−5 (Acre) a UTC−2 (Fernando de Noronha).
fn fuso_do_brasil(minutos: i64) -> bool {
    (-5 * 60..=-2 * 60).contains(&minutos)
}

fn fuso_legivel(minutos: i64) -> String {
    let m = minutos.abs();
    format!("UTC{}{:02}:{:02}", if minutos < 0 { '−' } else { '+' }, m / 60, m % 60)
}

/// "5 min", "3 h 12 min", "2 dias e 4 h" (como no aviso do programa).
fn por_extenso(ms: i64) -> String {
    let minutos = ms.abs() / 60_000;
    let (dias, horas) = (minutos / 1440, minutos / 60);
    if dias > 0 {
        let d = if dias == 1 { "1 dia".to_owned() } else { format!("{dias} dias") };
        return if horas % 24 == 0 { d } else { format!("{d} e {} h", horas % 24) };
    }
    match (horas, minutos % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

fn dia(ms: i64, fuso: i64) -> String {
    DateTime::from_timestamp_millis(ms + fuso * 60_000).map_or_else(String::new, |d| d.format("%d/%m/%Y").to_string())
}

/// O texto dos painéis para um relógio `diferenca` ms à frente da hora certa (nula: sem resposta da
/// internet), que marca `agora` no `fuso` (minutos). `docker`: a hora é a do computador que roda o
/// contêiner, e o fuso é o da variável TZ.
fn montar(diferenca: Option<i64>, agora: i64, fuso: i64, docker: bool) -> Value {
    let fuso_certo = fuso_do_brasil(fuso);
    let do_fuso = if docker {
        "Acerte a variável TZ do contêiner (em geral, America/Sao_Paulo)."
    } else {
        "Acerte o fuso horário do computador do servidor."
    };
    if let Some(d) = diferenca.filter(|d| d.abs() >= relogio::LIMITE_MS) {
        let quanto = format!("{} {}", por_extenso(d), if d > 0 { "adiantado" } else { "atrasado" });
        let marca = dia(agora, fuso);
        // Com o fuso também errado, o dia certo é o de Brasília.
        let hoje = dia(agora - d, if fuso_certo { fuso } else { -180 });
        let efeito = if marca != hoje {
            format!(" e marca {marca}, mas hoje é {hoje}. As notas saem com a data errada.")
        } else if d > 0 {
            ". A SEFIN recusa nota com a hora à frente da certa.".to_owned()
        } else {
            ". As notas saem com a hora errada.".to_owned()
        };
        let onde = if docker { "que roda o Docker" } else { "do servidor" };
        let outro = if fuso_certo {
            String::new()
        } else {
            format!(" O fuso horário também está errado ({}). {do_fuso}", fuso_legivel(fuso))
        };
        return json!({
            "situacao": "errado",
            "resumo": quanto,
            "aviso": format!("O relógio do servidor está {quanto}{efeito} Acerte a data e a hora do computador {onde}.{outro}"),
        });
    }
    if !fuso_certo {
        let f = fuso_legivel(fuso);
        return json!({
            "situacao": "errado",
            "resumo": format!("fuso {f}, fora do Brasil"),
            "aviso": format!(
                "O fuso horário do servidor está em {f}, fora dos fusos do Brasil. A data e a hora das notas podem sair erradas. {do_fuso}"
            ),
        });
    }
    match diferenca {
        Some(_) => json!({"situacao": "certo", "resumo": "certo", "aviso": null}),
        None => json!({"situacao": "sem_resposta", "resumo": "não conferido: sem resposta da internet", "aviso": null}),
    }
}

/// Uma conferência e quanto falta para a próxima.
struct Conferido {
    em: Instant,
    marcava: DateTime<FixedOffset>,
    diferenca: Option<i64>,
    proxima: Duration,
}

impl Conferido {
    /// Alguém acertou a hora ou o fuso depois da conferência (o relógio andou mais, ou menos, que o tempo).
    fn mexeram(&self, agora: DateTime<FixedOffset>, passou: Duration) -> bool {
        let andou = agora.timestamp_millis() - self.marcava.timestamp_millis();
        (andou - passou.as_millis() as i64).abs() >= MEXERAM_MS || agora.offset() != self.marcava.offset()
    }
}

fn conferir(anterior: Option<&Conferido>, docker: bool) -> Conferido {
    let r = relogio::conferir();
    let (em, marcava) = (Instant::now(), Local::now().fixed_offset());
    let agora = r["agora"].as_i64().unwrap_or_else(|| marcava.timestamp_millis());
    let fuso = i64::from(marcava.offset().local_minus_utc()) / 60;
    // A internet caiu e ninguém mexeu na hora: continua valendo a diferença que já se sabia.
    let diferenca = r["certa"].as_i64().map(|certa| agora - certa).or_else(|| {
        anterior.filter(|a| !a.mexeram(marcava, a.em.elapsed())).and_then(|a| a.diferenca)
    });
    let novo = montar(diferenca, agora, fuso, docker);
    let errado = novo["situacao"] == "errado";
    let mut atual = ATUAL.lock().unwrap_or_else(PoisonError::into_inner);
    let estava = atual.as_ref().is_some_and(|v| v["situacao"] == "errado");
    if errado != estava {
        let resumo = novo["resumo"].as_str().unwrap_or_default();
        if errado {
            registro::aviso("servidor", &format!("relogio=errado aviso_nos_paineis=sim {resumo}"));
        } else {
            registro::info("servidor", &format!("relogio={resumo} aviso_nos_paineis=nao"));
        }
    }
    *atual = Some(novo);
    let proxima = if errado {
        ERRADO
    } else if diferenca.is_some() {
        CERTO
    } else {
        SEM_RESPOSTA
    };
    Conferido { em, marcava, diferenca, proxima }
}

/// Confere logo depois da partida, de tempos em tempos e quando alguém mexe na hora: o aviso some até
/// meio minuto depois de o relógio ser acertado.
pub(super) fn iniciar() {
    let docker = std::path::Path::new("/.dockerenv").exists();
    let _ = thread::Builder::new().name("relogio-servidor".into()).spawn(move || {
        thread::sleep(Duration::from_secs(3));
        let mut ultimo = conferir(None, docker);
        loop {
            thread::sleep(OLHAR);
            let passou = ultimo.em.elapsed();
            if passou >= ultimo.proxima || ultimo.mexeram(Local::now().fixed_offset(), passou) {
                ultimo = conferir(Some(&ultimo), docker);
            }
        }
    });
}

#[cfg(test)]
mod testes {
    use super::*;

    const AGORA: i64 = 1_797_674_400_000; // 19/12/2026 07:00 em Brasília
    const HORA: i64 = 3_600_000;

    fn aviso(diferenca: Option<i64>, fuso: i64, docker: bool) -> String {
        montar(diferenca, AGORA, fuso, docker)["aviso"].as_str().unwrap_or_default().to_owned()
    }

    #[test]
    fn relogio_certo_nao_avisa() {
        for d in [0, 59_000, -59_000] {
            let v = montar(Some(d), AGORA, -180, false);
            assert_eq!((v["situacao"].as_str(), v["aviso"].is_null()), (Some("certo"), true), "{v}");
        }
        for fuso in [-300, -240, -180, -120] {
            assert_eq!(montar(Some(0), AGORA, fuso, true)["situacao"], "certo");
        }
        assert_eq!(montar(None, AGORA, -180, false)["situacao"], "sem_resposta");
    }

    #[test]
    fn hora_errada_diz_quanto_e_o_que_fazer() {
        assert_eq!(
            aviso(Some(5 * 60_000), -180, false),
            "O relógio do servidor está 5 min adiantado. A SEFIN recusa nota com a hora à frente da certa. \
             Acerte a data e a hora do computador do servidor."
        );
        assert_eq!(
            aviso(Some(-(3 * HORA + 12 * 60_000)), -180, true),
            "O relógio do servidor está 3 h 12 min atrasado. As notas saem com a hora errada. \
             Acerte a data e a hora do computador que roda o Docker."
        );
        // Outro dia: mostra as duas datas.
        assert_eq!(
            aviso(Some(-(48 + 4) * HORA), -180, false),
            "O relógio do servidor está 2 dias e 4 h atrasado e marca 19/12/2026, mas hoje é 21/12/2026. \
             As notas saem com a data errada. Acerte a data e a hora do computador do servidor."
        );
        assert_eq!(montar(Some(-24 * HORA), AGORA, -180, false)["resumo"], "1 dia atrasado");
    }

    #[test]
    fn fuso_fora_do_brasil_avisa_mesmo_sem_internet() {
        for diferenca in [Some(0), None] {
            assert_eq!(
                aviso(diferenca, 0, true),
                "O fuso horário do servidor está em UTC+00:00, fora dos fusos do Brasil. A data e a hora das \
                 notas podem sair erradas. Acerte a variável TZ do contêiner (em geral, America/Sao_Paulo)."
            );
        }
        let os_dois = aviso(Some(HORA), 330, false);
        assert!(os_dois.contains("1 h adiantado") && os_dois.contains("também está errado (UTC+05:30). Acerte o fuso"), "{os_dois}");
    }

    #[test]
    fn percebe_quando_mexem_na_hora_ou_no_fuso() {
        let em = |ms: i64, fuso: i32| {
            DateTime::from_timestamp_millis(ms).unwrap().with_timezone(&FixedOffset::east_opt(fuso * 60).unwrap())
        };
        let c = Conferido { em: Instant::now(), marcava: em(AGORA, -180), diferenca: Some(0), proxima: CERTO };
        let minuto = Duration::from_secs(60);
        assert!(!c.mexeram(em(AGORA + 60_000, -180), minuto));
        assert!(!c.mexeram(em(AGORA + 75_000, -180), minuto), "ajuste pequeno do próprio Windows");
        assert!(c.mexeram(em(AGORA + HORA, -180), minuto));
        assert!(c.mexeram(em(AGORA - HORA, -180), minuto));
        assert!(c.mexeram(em(AGORA + 60_000, 0), minuto));
    }
}
