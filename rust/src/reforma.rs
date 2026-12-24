//! Datas da Reforma Tributária que mudam o que vai na DPS (sem rede e sem banco: vale também
//! para o navegador). O cálculo do IBS e da CBS é da SEFIN; aqui fica só o que o contribuinte
//! informa.
//!
//! - PIS e COFINS acabam em 28/02/2027. A LC 214/2025 (art. 542) dizia 31/12/2026, mas o STF
//!   homologou em 21/12/2026 (ADIs 8.053 e 8.071) o acordo que mantém o regime de 31/12/2026 em
//!   janeiro e fevereiro e começa a cobrar a CBS, o IBS novo e o Imposto Seletivo em 01/03/2027.
//!   Nota com competência a partir dessa data não tem apuração própria de PIS/COFINS.
//! - A retenção na fonte dos serviços (Lei 10.833/2003, arts. 30 e 31) passa a ser só da CSLL, de
//!   1% (redação do art. 509 da LC 214/2025), na mesma data: enquanto PIS e COFINS são cobrados,
//!   seguem os 4,65% (CSLL 1%, PIS 0,65% e COFINS 3%).
//! - O IRRF (1,5%) não muda.
//!
//! A decisão vale desde já, mas ainda vai ao plenário do STF. Se ela cair, a data volta a ser
//! 01/01/2027: mude [`INICIO_CBS`] aqui e `inicioCbs` em `lib/flutter/telas/reforma.dart`. O prazo
//! para INFORMAR o IBS e a CBS na nota é outro (`cadastro::rtc_required`), e as alíquotas do destaque
//! já são as de 2027 desde 01/01/2027 (`ibs_cbs::da_lei`).

use std::collections::HashMap;
use std::sync::OnceLock;

/// Primeira competência sem PIS/COFINS e com a CBS cobrada.
pub const INICIO_CBS: &str = "2027-03-01";

/// A competência (AAAA-MM-DD) já é da fase sem PIS/COFINS?
pub fn sem_pis_cofins(competencia: &str) -> bool {
    competencia.trim().get(..10).is_some_and(|d| d >= INICIO_CBS)
}

/// O que compõe o vRetCSLL em cada tipo de retenção.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retidas {
    pub pis: bool,
    pub cofins: bool,
    pub csll: bool,
}

/// `tpRetPisCofins` "indica quais contribuições retidas na fonte compõem o campo vRetCSLL"
/// (Anexo I do leiaute 1.02, 10/12/2026). O tipo 1 (notas de antes da NT 007) segue com as três,
/// como o Baiacu sempre mandou.
pub fn retidas(tipo: &str) -> Retidas {
    let (pis, cofins, csll) = match tipo.trim() {
        "0" => (false, false, false),
        "2" | "8" => (false, false, true),
        "4" => (true, true, false),
        "5" => (true, false, false),
        "6" => (false, true, false),
        "7" => (false, true, true),
        "9" => (true, false, true),
        _ => (true, true, true),
    };
    Retidas { pis, cofins, csll }
}

// ---- a redução de cada classificação ----------------------------------------------------------- //

/// Como a classificação tributária (cClassTrib) trata a alíquota.
#[derive(Debug, Clone, PartialEq)]
pub struct Classe {
    /// "Padrão", "Fixa", "Uniforme setorial", "Uniforme nacional (referência)" ou "Sem alíquota".
    pub tipo: String,
    /// Percentual de redução da alíquota (70 = 70%).
    pub reducao_cbs: u32,
    pub reducao_ibs: u32,
}

/// A tabela da calculadora oficial, dentro do programa: a mesma nos três alvos e no navegador.
fn classes() -> &'static HashMap<String, Classe> {
    static C: OnceLock<HashMap<String, Classe>> = OnceLock::new();
    C.get_or_init(|| {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../recursos/ibs_cbs_reducoes.json")).unwrap_or_default();
        let inteiro = |v: &serde_json::Value| v.as_u64().unwrap_or(0).min(100) as u32;
        let Some(m) = v["classes"].as_object() else { return HashMap::new() };
        m.iter()
            .map(|(codigo, c)| {
                let classe = Classe {
                    tipo: c["tipo"].as_str().unwrap_or("").to_string(),
                    reducao_cbs: inteiro(&c["cbs"]),
                    reducao_ibs: inteiro(&c["ibs"]),
                };
                (codigo.clone(), classe)
            })
            .collect()
    })
}

pub fn classe(codigo: &str) -> Option<&'static Classe> {
    classes().get(codigo.trim())
}

/// O que a classificação faz com a alíquota, numa frase para as telas do serviço (vazio quando o
/// código não está na tabela).
pub fn explicacao(codigo: &str) -> String {
    const QUEM: &str = "O Baiacu envia a classificação, e a SEFIN aplica as alíquotas na emissão.";
    let Some(c) = classe(codigo) else { return String::new() };
    let efeito = match (c.tipo.as_str(), c.reducao_cbs, c.reducao_ibs) {
        ("Sem alíquota", _, _) => "Sem IBS e CBS a pagar nesta nota.".to_string(),
        ("Fixa", _, _) => "Alíquota fixa, própria desta classificação.".to_string(),
        ("Uniforme setorial", _, _) => "Alíquota própria do setor.".to_string(),
        (_, 0, 0) => "Alíquota cheia, sem redução.".to_string(),
        (_, 100, 100) => "Redução de 100%: IBS e CBS zerados.".to_string(),
        (_, cbs, ibs) if cbs == ibs => format!("Redução de {cbs}% nas alíquotas do IBS e da CBS."),
        (_, cbs, ibs) => format!("Redução de {cbs}% na CBS e de {ibs}% no IBS."),
    };
    format!("{efeito} {QUEM}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virada_e_pela_competencia() {
        for d in ["2026-01-01", "2026-12-31", "2027-01-01", "2027-02-28", "", "2026", "{auto}"] {
            assert!(!sem_pis_cofins(d), "{d}");
        }
        for d in ["2027-03-01", "2027-06-30", "2028-01-01", " 2033-12-31 "] {
            assert!(sem_pis_cofins(d), "{d}");
        }
    }

    #[test]
    fn cada_tipo_de_retencao_soma_o_que_diz() {
        let t = |x: &str| {
            let r = retidas(x);
            (r.pis, r.cofins, r.csll)
        };
        assert_eq!(t("0"), (false, false, false));
        assert_eq!(t("1"), (true, true, true));
        assert_eq!(t("2"), (false, false, true));
        assert_eq!(t("3"), (true, true, true));
        assert_eq!(t("4"), (true, true, false));
        assert_eq!(t("5"), (true, false, false));
        assert_eq!(t("6"), (false, true, false));
        assert_eq!(t("7"), (false, true, true));
        assert_eq!(t("8"), (false, false, true));
        assert_eq!(t("9"), (true, false, true));
    }
}
