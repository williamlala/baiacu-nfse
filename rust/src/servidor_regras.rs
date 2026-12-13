//! Regras que o administrador define no painel do Baiacu NFS-e Server e valem para todos os
//! computadores clientes: ambiente, série e número travados, a sincronização do Cofre e quanto
//! tempo a sessão de um computador espera por ele depois de uma queda da conexão.
//!
//! Ficam num arquivo da pasta de dados do servidor (`regras.json`), e não no banco: o painel
//! precisa ler e mudar as regras mesmo antes de alguém entrar, quando a chave do banco ainda não
//! foi liberada.
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{PoisonError, RwLock},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cofre;
use crate::erro::{Erro, Res};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Regras {
    /// Ambiente, série e número ficam os gravados no servidor: nenhum computador muda.
    pub ambiente_fixo: bool,
    /// O servidor sincroniza o Cofre sozinho, de tempos em tempos.
    pub cofre_automatico: bool,
    /// "atual" = o ambiente gravado no prestador; "ambos" = produção e homologação.
    pub cofre_ambientes: String,
    /// Minutos entre as rodadas automáticas (um de `cofre::INTERVALOS`).
    pub cofre_intervalo: i64,
    /// Os computadores podem pedir a sincronização do prestador em uso.
    pub sincronizacao_manual: bool,
    /// Segundos que a sessão de um computador espera por ele depois de uma queda da conexão
    /// (de `TOLERANCIA_MINIMA` a `TOLERANCIA_MAXIMA`): nesse tempo o computador reconecta
    /// sozinho, sem perder o que estava na tela nem as edições em andamento.
    pub tolerancia_queda: i64,
}

/// Limites da tolerância a quedas, em segundos. Abaixo do mínimo o computador mal tem tempo de
/// reconectar; o teto limita quanto tempo um computador que caiu e não volta segura as edições
/// que reservou (ninguém mais edita aqueles cadastros nesse tempo).
pub const TOLERANCIA_MINIMA: i64 = 15;
pub const TOLERANCIA_MAXIMA: i64 = 600;
pub const TOLERANCIA_PADRAO: i64 = 90;

impl Default for Regras {
    fn default() -> Self {
        Self {
            ambiente_fixo: false,
            cofre_automatico: false,
            cofre_ambientes: "atual".into(),
            cofre_intervalo: 60,
            sincronizacao_manual: true,
            tolerancia_queda: TOLERANCIA_PADRAO,
        }
    }
}

impl Regras {
    fn conferir(&self) -> Res<()> {
        if !matches!(self.cofre_ambientes.as_str(), "atual" | "ambos") {
            return Err(Erro::valor("Ambientes da sincronização inválidos."));
        }
        if !cofre::INTERVALOS.contains(&self.cofre_intervalo) {
            return Err(Erro::valor("Intervalo da sincronização inválido."));
        }
        if !(TOLERANCIA_MINIMA..=TOLERANCIA_MAXIMA).contains(&self.tolerancia_queda) {
            return Err(Erro::valor(limites_tolerancia()));
        }
        Ok(())
    }

    /// A configuração do Cofre que vale no servidor: todos os prestadores com certificado.
    pub(crate) fn config_do_cofre(&self) -> cofre::Config {
        cofre::Config {
            ambientes: self.cofre_ambientes.clone(),
            automatica: self.cofre_automatico,
            prestadores: "todos".into(),
            intervalo: self.cofre_intervalo,
        }
    }

    /// Para o painel e para os computadores clientes.
    pub fn json(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_else(|_| json!({}));
        v["opcoes_intervalo"] = json!(cofre::INTERVALOS);
        v["tolerancia_minima"] = json!(TOLERANCIA_MINIMA);
        v["tolerancia_maxima"] = json!(TOLERANCIA_MAXIMA);
        v
    }
}

struct Estado {
    arquivo: Option<PathBuf>,
    regras: Regras,
}

static ESTADO: RwLock<Estado> = RwLock::new(Estado {
    arquivo: None,
    regras: Regras {
        ambiente_fixo: false,
        cofre_automatico: false,
        cofre_ambientes: String::new(),
        cofre_intervalo: 60,
        sincronizacao_manual: true,
        tolerancia_queda: TOLERANCIA_PADRAO,
    },
});

/// Lê as regras do arquivo (ou o padrão, se ele não existe ou não é válido).
pub fn carregar(arquivo: PathBuf) {
    let regras = fs::read(&arquivo)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Regras>(&bytes).ok())
        .filter(|r| r.conferir().is_ok())
        .unwrap_or_default();
    let mut estado = ESTADO.write().unwrap_or_else(PoisonError::into_inner);
    estado.arquivo = Some(arquivo);
    estado.regras = regras;
}

/// As regras em vigor.
pub fn atuais() -> Regras {
    let estado = ESTADO.read().unwrap_or_else(PoisonError::into_inner);
    if estado.arquivo.is_none() {
        return Regras::default();
    }
    estado.regras.clone()
}

/// A tolerância como aparece nos painéis e na lista de operações: minutos inteiros ou com meio
/// minuto ("1,5 minuto", "2,5 minutos"); o resto, em segundos.
pub fn rotulo_tolerancia(segundos: i64) -> String {
    match segundos {
        60 => "1 minuto".to_owned(),
        90 => "1,5 minuto".to_owned(),
        s if s >= 60 && s % 60 == 0 => format!("{} minutos", s / 60),
        s if s > 60 && s % 30 == 0 => format!("{},5 minutos", s / 60),
        s => format!("{s} segundos"),
    }
}

/// A frase dos limites, para as recusas.
pub fn limites_tolerancia() -> String {
    format!(
        "A tolerância a quedas vai de {} a {}.",
        rotulo_tolerancia(TOLERANCIA_MINIMA),
        rotulo_tolerancia(TOLERANCIA_MAXIMA)
    )
}

/// Lê a tolerância digitada (painel de terminal): segundos inteiros ou minutos, com vírgula ou
/// ponto ("1,5"). Minutos quebrados viram o segundo mais próximo.
pub fn ler_tolerancia(texto: &str, em_minutos: bool) -> Result<i64, String> {
    let texto = texto.trim().replace(',', ".");
    let invalido = || {
        if em_minutos {
            "Informe os minutos com um número, como 2 ou 1,5.".to_owned()
        } else {
            "Informe os segundos com um número inteiro, como 90.".to_owned()
        }
    };
    let segundos = if em_minutos {
        let minutos: f64 = texto.parse().map_err(|_| invalido())?;
        if !minutos.is_finite() || minutos < 0.0 || minutos > 1e6 {
            return Err(invalido());
        }
        (minutos * 60.0).round() as i64
    } else {
        texto.parse::<i64>().map_err(|_| invalido())?
    };
    if (TOLERANCIA_MINIMA..=TOLERANCIA_MAXIMA).contains(&segundos) {
        Ok(segundos)
    } else {
        Err(limites_tolerancia())
    }
}

/// Quanto tempo a sessão de um computador espera por ele depois de uma queda da conexão.
pub fn tolerancia_queda() -> Duration {
    let estado = ESTADO.read().unwrap_or_else(PoisonError::into_inner);
    let segundos = if estado.arquivo.is_none() { TOLERANCIA_PADRAO } else { estado.regras.tolerancia_queda };
    Duration::from_secs(segundos.unsigned_abs())
}

/// Confere, grava (arquivo ao lado + troca de nome) e passa a valer na hora. Os campos que não
/// vierem continuam como estão: o painel de terminal manda só o que mudou, e uma regra não pode
/// voltar ao padrão porque outra foi alterada.
pub fn definir(novas: &Value) -> Res<Regras> {
    let invalidas = || Erro::valor("Regras do servidor inválidas.");
    let mudancas = novas.as_object().ok_or_else(invalidas)?;
    let mut estado = ESTADO.write().unwrap_or_else(PoisonError::into_inner);
    let arquivo = estado
        .arquivo
        .clone()
        .ok_or_else(|| Erro::runtime("As regras do servidor ainda não foram carregadas."))?;
    let mut combinadas = serde_json::to_value(&estado.regras).map_err(|_| invalidas())?;
    let campos = combinadas.as_object_mut().ok_or_else(invalidas)?;
    for (chave, valor) in mudancas {
        campos.insert(chave.clone(), valor.clone());
    }
    let regras: Regras = serde_json::from_value(combinadas).map_err(|_| invalidas())?;
    regras.conferir()?;
    let provisorio = arquivo.with_extension("json.tmp");
    let gravar = || -> Res<()> {
        let mut saida = fs::File::create(&provisorio)?;
        saida.write_all(&serde_json::to_vec_pretty(&regras)?)?;
        saida.sync_all()?;
        drop(saida);
        fs::rename(&provisorio, &arquivo)?;
        Ok(())
    };
    if let Err(e) = gravar() {
        let _ = fs::remove_file(&provisorio);
        return Err(e);
    }
    estado.regras = regras.clone();
    Ok(regras)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn grava_confere_e_recarrega() {
        let pasta = std::env::temp_dir().join(format!("baiacu-regras-{}", std::process::id()));
        fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("regras.json");
        carregar(arquivo.clone());
        assert_eq!(atuais(), Regras::default());
        assert!(definir(&json!({"cofre_intervalo": 7})).is_err());
        assert!(definir(&json!({"cofre_ambientes": "todos"})).is_err());
        let novas = definir(&json!({"ambiente_fixo": true, "cofre_automatico": true, "cofre_intervalo": 30})).unwrap();
        assert!(novas.ambiente_fixo && novas.cofre_automatico && novas.sincronizacao_manual);
        carregar(arquivo.clone());
        assert_eq!(atuais().cofre_intervalo, 30);
        let cfg = atuais().config_do_cofre();
        assert_eq!((cfg.prestadores.as_str(), cfg.intervalo), ("todos", 30));
        // Só o que mudou (como manda o painel de terminal): as outras regras continuam.
        let parcial = definir(&json!({"sincronizacao_manual": false})).unwrap();
        assert!(parcial.ambiente_fixo && parcial.cofre_automatico && !parcial.sincronizacao_manual);
        assert_eq!(parcial.cofre_intervalo, 30);
        assert!(definir(&json!({"ambiente_fixo": "sim"})).is_err());
        // Tolerância a quedas: qualquer valor de 15 s a 10 min; o arquivo antigo, sem ela, fica no
        // padrão.
        assert_eq!(atuais().tolerancia_queda, 90);
        for fora in [14, 601, 0, -90] {
            let erro = definir(&json!({"tolerancia_queda": fora})).unwrap_err();
            assert_eq!(erro.msg, "A tolerância a quedas vai de 15 segundos a 10 minutos.");
        }
        assert!(definir(&json!({"tolerancia_queda": 1.5})).is_err());
        for valido in [15, 45, 75, 600] {
            assert_eq!(definir(&json!({"tolerancia_queda": valido})).unwrap().tolerancia_queda, valido);
        }
        assert_eq!(definir(&json!({"tolerancia_queda": 300})).unwrap().tolerancia_queda, 300);
        assert_eq!(tolerancia_queda(), Duration::from_secs(300));
        assert_eq!(atuais().json()["tolerancia_minima"], 15);
        assert_eq!(atuais().json()["tolerancia_maxima"], 600);
        let parcial = definir(&json!({"tolerancia_queda": 90})).unwrap();
        assert!(definir(&json!(["ambiente_fixo"])).is_err());
        carregar(arquivo.clone());
        assert_eq!(atuais(), parcial);
        let _ = fs::remove_dir_all(&pasta);
    }

    #[test]
    fn tolerancia_digitada_e_rotulo() {
        let rotulos = [
            (15, "15 segundos"), (45, "45 segundos"), (60, "1 minuto"), (75, "75 segundos"),
            (90, "1,5 minuto"), (120, "2 minutos"), (150, "2,5 minutos"), (155, "155 segundos"),
            (600, "10 minutos"),
        ];
        for (segundos, rotulo) in rotulos {
            assert_eq!(rotulo_tolerancia(segundos), rotulo);
        }
        assert_eq!(ler_tolerancia(" 90 ", false), Ok(90));
        assert_eq!(ler_tolerancia("15", false), Ok(15));
        assert_eq!(ler_tolerancia("1,5", true), Ok(90));
        assert_eq!(ler_tolerancia("1.25", true), Ok(75));
        assert_eq!(ler_tolerancia("10", true), Ok(600));
        assert_eq!(ler_tolerancia("0,25", true), Ok(15));
        // 1,33 minuto = 79,8 s: vale o segundo mais próximo.
        assert_eq!(ler_tolerancia("1,33", true), Ok(80));
        let limites = Err("A tolerância a quedas vai de 15 segundos a 10 minutos.".to_owned());
        for (texto, minutos) in [("14", false), ("601", false), ("0", false), ("-30", false), ("10,1", true), ("0,2", true)] {
            assert_eq!(ler_tolerancia(texto, minutos), limites, "{texto}");
        }
        for (texto, minutos) in [("", false), ("1,5", false), ("abc", false), ("", true), ("NaN", true), ("inf", true), ("1e400", true)] {
            assert!(ler_tolerancia(texto, minutos).is_err_and(|e| e.starts_with("Informe")), "{texto}");
        }
    }
}
