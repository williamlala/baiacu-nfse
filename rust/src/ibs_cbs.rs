//! Estimativa do IBS e da CBS de uma nota, para a prévia e para o valor a receber. Só informa: a
//! DPS não tem campo de alíquota, de redução nem de valor do IBS/CBS. Leva a classificação
//! (CST e cClassTrib), e quem calcula e rejeita diferença é a SEFIN Nacional, com a calculadora
//! oficial (Anexo I do leiaute 1.02, 10/12/2026).
//!
//! O cálculo é o do Anexo I:
//! - base = vServ − desconto incondicionado − ajustes (parcelas fora da base da locação vezes a
//!   copropriedade, ou documentos de reembolso) − ISSQN e, só até 28/02/2027, − PIS − COFINS;
//! - alíquota efetiva = alíquota × (1 − redução da classificação), sem arredondar, e o valor
//!   arredondado em centavos (conferido com as notas 107 e 108 de homologação, 18/12/2026);
//! - total da nota (vTotNF) = líquido até 28/02/2027; de março em diante, líquido + CBS + IBS
//!   (`reforma::INICIO_CBS`).
//!
//! Alíquotas (a calculadora oficial vem primeiro; sem resposta dela, valem estas):
//! - 2026: CBS 0,9% (LC 214/2025, art. 346) e IBS estadual 0,1% (art. 343);
//! - 2027: CBS de referência 10,5% (Resolução do Senado nº 61, de 10/12/2026) menos 0,1 ponto (LC 214,
//!   art. 347) = 10,4%; IBS 0,05% estadual e 0,05% municipal (art. 344). Em janeiro e fevereiro o
//!   destaque já leva essas alíquotas, ainda como teste e sem cobrança (comunicado conjunto
//!   RFB/CGIBS de 23/12/2026, depois do acordo homologado no STF em 21/12/2026);
//! - 2028 em diante: a alíquota da CBS ainda não foi fixada.
//!
//! Na homologação a SEFIN usa os parâmetros da calculadora de testes (CBS 11,2%).
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::{Value, json};

use crate::cofre::{Http, RespostaHttp};
use crate::danfse_dados::{moeda, percentual};
use crate::erro::{Erro, Res};
use crate::xml::{self, Elemento};
use crate::reforma::{self, classe, explicacao};
use crate::registro;

const LOG: &str = "ibs_cbs";
const PRODUCAO: &str =
    "https://consumo.tributos.gov.br/servico/calcular-tributos-consumo/api/calculadora/dados-abertos";
const TESTES: &str =
    "https://piloto-cbs.tributos.gov.br/servico/calculadora-consumo/api/calculadora/dados-abertos";
/// Curto: a estimativa não segura a prévia, e sem resposta vale a tabela da lei.
const TEMPO: crate::rede::Tempo = crate::rede::Tempo { conectar: 5.0, ler: 8.0 };
const VALE_ACHADA: Duration = Duration::from_secs(6 * 3600);
const VALE_SEM: Duration = Duration::from_secs(1800);
const MAX_GUARDADAS: usize = 200;
const LIMITE: u64 = 64 << 10;

// ---- textos ------------------------------------------------------------------------------------- //

/// "70%", "0,015%": sem zeros sobrando.
fn porcento(v: Decimal) -> String {
    format!("{}%", v.normalize().to_string().replace('.', ","))
}

/// "10,40%", "0,015%": pelo menos duas casas.
fn aliquota_texto(v: Decimal) -> String {
    let v = v.normalize();
    if v.scale() <= 2 { percentual(&format!("{v:.2}")) } else { porcento(v.round_dp(4)) }
}

// ---- a nota ------------------------------------------------------------------------------------ //

fn texto_de(e: Option<&Elemento>) -> String {
    e.map(|e| e.textos().concat().trim().to_string()).unwrap_or_default()
}

fn decimal(v: &str) -> Decimal {
    Decimal::from_str(v.trim()).unwrap_or_default()
}

fn centavos(v: Decimal) -> Decimal {
    v.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn reais(v: Decimal) -> String {
    moeda(&format!("{:.2}", centavos(v)))
}

fn sem_estimativa(motivo: &str) -> Value {
    json!({ "estimar": false, "motivo": motivo })
}

fn soma_de(e: Option<&Elemento>, nome: &str) -> Decimal {
    e.map(|e| e.todos().into_iter().filter(|x| x.nome == nome).map(|x| decimal(&texto_de(Some(x)))).sum())
        .unwrap_or_default()
}

/// O que é preciso para estimar o IBS e a CBS desta DPS, sem rede. `estimar` sai falso, com o
/// motivo, quando a nota não tem IBS/CBS ou o cálculo é próprio da classificação.
pub fn consulta_da_dps(xml_dps: &[u8], ambiente: &str) -> Value {
    let Ok(raiz) = xml::ler(xml_dps) else {
        return sem_estimativa("A DPS não pôde ser lida.");
    };
    let inf = if raiz.nome == "infDPS" { Some(&raiz) } else { raiz.achar("infDPS") };
    let Some(inf) = inf else {
        return sem_estimativa("A DPS não pôde ser lida.");
    };
    let t = |caminho: &[&str]| texto_de(inf.achar_caminho(caminho));
    let n = |caminho: &[&str]| decimal(&t(caminho));

    let Some(ibscbs) = inf.achar("IBSCBS") else {
        // Sem o grupo, a SEFIN não calcula IBS/CBS: o cartão nem aparece.
        return json!({ "estimar": false, "sem_grupo": true });
    };
    let codigo = t(&["IBSCBS", "valores", "trib", "cClassTrib"]);
    let competencia = t(&["dCompet"]);
    let mut r = json!({
        "classe": codigo,
        "classe_texto": crate::catalogo::classtrib_rotulo(&codigo),
        "explicacao": explicacao(&codigo),
        "competencia": competencia,
        "competencia_texto": chrono::NaiveDate::parse_from_str(&competencia, "%Y-%m-%d")
            .map(|d| d.format("%d/%m/%Y").to_string())
            .unwrap_or_default(),
    });
    let mut nao = |motivo: &str| {
        r["estimar"] = json!(false);
        r["motivo"] = json!(motivo);
        r.clone()
    };
    if t(&["prest", "regTrib", "opSimpNac"]) != "1" {
        return nao(
            "Simples Nacional: o IBS e a CBS entram no DAS, a não ser para quem optar pelo regime regular. O Baiacu não estima os valores desta nota.",
        );
    }
    let Some(c) = classe(&codigo) else {
        return nao("Classificação fora da tabela do Baiacu: a SEFIN calcula os valores na emissão.");
    };
    match c.tipo.as_str() {
        "Sem alíquota" => return nao("Esta classificação não tem IBS e CBS a pagar."),
        "Padrão" => {}
        _ => return nao("Esta classificação tem alíquota própria: a SEFIN calcula os valores na emissão."),
    }
    if t(&["IBSCBS", "valores", "trib", "CST"]) == "515" || ibscbs.todos().iter().any(|e| e.nome == "gDif") {
        return nao("Nota com diferimento: a SEFIN calcula os valores na emissão.");
    }
    if inf.todos().iter().any(|e| e.nome == "tpEnteGov") {
        return nao("Compra governamental: a alíquota tem um redutor próprio, e a SEFIN calcula os valores na emissão.");
    }

    let v_serv = n(&["valores", "vServPrest", "vServ"]);
    let incondicionado = n(&["valores", "vDescCondIncond", "vDescIncond"]);
    let condicionado = n(&["valores", "vDescCondIncond", "vDescCond"]);
    // Locação: as parcelas fora da base são do imóvel inteiro e contam pela parte do locador.
    let parcelas = soma_de(Some(ibscbs), "vAjusteBCLocImoveis");
    let parte = t(&["IBSCBS", "imovel", "gLocacao", "pCopropriedade"]);
    let parte = if parte.is_empty() { Decimal::ONE_HUNDRED } else { decimal(&parte) };
    // Reembolsos e repasses (leiaute 1.01: gReeRepRes; 1.02: documentos de ajuste da base).
    let reembolsos =
        soma_de(Some(ibscbs), "vlrReeRepRes") + soma_de(inf.achar_caminho(&["valores", "vAjusteBC"]), "vAjusteAplic");
    let ajustes = centavos(parcelas * parte / Decimal::ONE_HUNDRED) + reembolsos;
    let fed = |campo: &str| n(&["valores", "trib", "tribFed", campo]);
    let retencoes = fed("vRetCP") + fed("vRetIRRF") + fed("vRetCSLL");
    let contribuicoes = if reforma::sem_pis_cofins(&competencia) {
        Decimal::ZERO
    } else {
        n(&["valores", "trib", "tribFed", "piscofins", "vPis"])
            + n(&["valores", "trib", "tribFed", "piscofins", "vCofins"])
    };
    let caminhos: [&[&str]; 3] =
        [&["IBSCBS", "imovel", "cMun"], &["toma", "end", "endNac", "cMun"], &["cLocEmi"]];
    let municipio = caminhos
        .iter()
        .map(|c| t(c))
        .find(|m| m.len() == 7 && m.bytes().all(|b| b.is_ascii_digit()))
        .unwrap_or_default();
    for (k, v) in [
        ("estimar", json!(true)),
        ("ambiente", json!(ambiente)),
        ("municipio", json!(municipio)),
        ("v_serv", json!(format!("{v_serv:.2}"))),
        ("desconto", json!(format!("{incondicionado:.2}"))),
        ("ajustes", json!(format!("{ajustes:.2}"))),
        ("contribuicoes", json!(format!("{contribuicoes:.2}"))),
        ("liquido", json!(format!("{:.2}", v_serv - incondicionado - condicionado - retencoes))),
        // Há ISSQN a descontar da base; com retenção, ele também sai do líquido.
        ("iss", json!(t(&["valores", "trib", "tribMun", "tribISSQN"]) == "1")),
        ("iss_retido", json!(matches!(t(&["valores", "trib", "tribMun", "tpRetISSQN"]).as_str(), "2" | "3"))),
    ] {
        r[k] = v;
    }
    r
}

// ---- as alíquotas ------------------------------------------------------------------------------ //

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aliquotas {
    pub cbs: Decimal,
    pub ibs_uf: Decimal,
    pub ibs_mun: Decimal,
}

/// Percentual em centésimos: 1040 = 10,40%.
const fn pct(centesimos: u32) -> Decimal {
    Decimal::from_parts(centesimos, 0, 0, false, 2)
}

const FONTE_TESTES: &str =
    "Alíquotas do ambiente de testes da Receita (homologação). Em produção são outras.";

/// As alíquotas que valem sem a resposta da calculadora oficial.
pub fn da_lei(ambiente: &str, competencia: &str) -> Option<(Aliquotas, &'static str)> {
    let ano = competencia.get(..4)?;
    if ambiente != "1" {
        return matches!(ano, "2026" | "2027" | "2028")
            .then_some((Aliquotas { cbs: pct(1120), ibs_uf: pct(5), ibs_mun: pct(5) }, FONTE_TESTES));
    }
    match ano {
        "2026" => Some((
            Aliquotas { cbs: pct(90), ibs_uf: pct(10), ibs_mun: pct(0) },
            "Alíquotas de 2026: LC 214/2025, arts. 343 e 346.",
        )),
        "2027" => Some((
            Aliquotas { cbs: pct(1040), ibs_uf: pct(5), ibs_mun: pct(5) },
            if reforma::sem_pis_cofins(competencia) {
                "Alíquotas de 2027: CBS de 10,5% (Resolução do Senado nº 61/2026) menos 0,1 ponto e IBS de 0,1% (LC 214/2025, arts. 344 e 347)."
            } else {
                "Alíquotas de 2027: CBS de 10,4% e IBS de 0,1%, já no destaque de janeiro e fevereiro (comunicado da Receita e do Comitê Gestor de 23/12/2026)."
            },
        )),
        _ => None,
    }
}

struct Guardada {
    quando: Instant,
    vale: Duration,
    aliquotas: Option<Aliquotas>,
}

fn guardadas() -> &'static Mutex<HashMap<String, Guardada>> {
    static G: OnceLock<Mutex<HashMap<String, Guardada>>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Esquece as respostas guardadas (testes).
pub fn esquecer() {
    if let Ok(mut g) = guardadas().lock() {
        g.clear();
    }
}

/// A alíquota da resposta: a própria do ente, quando existe (true), ou a de referência.
fn da_resposta(corpo: &[u8]) -> Option<(Decimal, bool)> {
    let v: Value = serde_json::from_slice(corpo).ok()?;
    let ler = |campo: &str| {
        v.get(campo)
            .filter(|x| x.is_number())
            .and_then(|x| Decimal::from_str(&x.to_string()).ok())
            .filter(|d| (Decimal::ZERO..=Decimal::ONE_HUNDRED).contains(d))
    };
    ler("aliquotaPropria").map(|d| (d, true)).or_else(|| ler("aliquotaReferencia").map(|d| (d, false)))
}

/// As alíquotas da calculadora oficial para o município e a data. None quando ela ainda não tem a
/// data (404) ou não responde: nada aqui vira erro para o usuário.
fn da_calculadora(ambiente: &str, municipio: &str, competencia: &str, http: Option<Http>) -> Option<Aliquotas> {
    if municipio.len() != 7 || chrono::NaiveDate::parse_from_str(competencia, "%Y-%m-%d").is_err() {
        return None;
    }
    let chave = format!("{ambiente}|{municipio}|{competencia}");
    if let Ok(g) = guardadas().lock()
        && let Some(x) = g.get(&chave).filter(|x| x.quando.elapsed() < x.vale)
    {
        return x.aliquotas;
    }
    let aliquotas = match perguntar(ambiente, municipio, competencia, http) {
        Ok(a) => {
            registro::info(
                LOG,
                &format!(
                    "Alíquotas do IBS/CBS em {competencia} (município {municipio}): CBS {}%, IBS {}% + {}%.",
                    a.cbs, a.ibs_uf, a.ibs_mun
                ),
            );
            Some(a)
        }
        Err(e) => {
            registro::info(
                LOG,
                &format!(
                    "Calculadora oficial sem alíquota do IBS/CBS para {competencia} ({}): valem as da lei.",
                    e.msg
                ),
            );
            None
        }
    };
    if let Ok(mut g) = guardadas().lock() {
        if g.len() >= MAX_GUARDADAS {
            g.clear();
        }
        let vale = if aliquotas.is_some() { VALE_ACHADA } else { VALE_SEM };
        g.insert(chave, Guardada { quando: Instant::now(), vale, aliquotas });
    }
    aliquotas
}

fn perguntar(ambiente: &str, municipio: &str, competencia: &str, http: Option<Http>) -> Res<Aliquotas> {
    let base = if ambiente == "1" { PRODUCAO } else { TESTES };
    let sessao = match http {
        Some(_) => None,
        None => Some(crate::rede::Sessao::nova(None, TEMPO, "Baiacu-NFS-e (tabelas)", false)?),
    };
    let buscar = |caminho: String| -> Res<(Decimal, bool)> {
        let url = format!("{base}/{caminho}");
        let (status, corpo): (u16, Vec<u8>) = match (http, &sessao) {
            (Some(h), _) => {
                let (s, _, c): RespostaHttp = h(&url)?;
                (s, c)
            }
            (None, Some(s)) => {
                if !crate::catalogo_fontes::host_permitido(&url) {
                    return Err(Erro::valor("endereço fora dos portais oficiais"));
                }
                let r = s.get_ate(&url, &[("Accept", "application/json")], LIMITE)?;
                (r.status, r.corpo)
            }
            (None, None) => return Err(Erro::valor("sem conexão")),
        };
        if status != 200 {
            return Err(Erro::valor(format!("HTTP {status}")));
        }
        da_resposta(&corpo).ok_or_else(|| Erro::valor("resposta ilegível"))
    };
    // Só a data e o código do município: nada da nota nem de quem emite.
    let (mut cbs, propria) = buscar(format!("aliquota-uniao?data={competencia}"))?;
    let (ibs_uf, _) = buscar(format!("aliquota-uf?codigoUf={}&data={competencia}", &municipio[..2]))?;
    let (ibs_mun, _) = buscar(format!("aliquota-municipio?codigoMunicipio={municipio}&data={competencia}"))?;
    // Em 2027 e 2028 a CBS cobrada é a de referência menos 0,1 ponto (LC 214, art. 347). Se a
    // calculadora só trouxer a de referência, o desconto é feito aqui.
    if !propria && matches!(&competencia[..4], "2027" | "2028") && cbs > Decimal::ONE {
        cbs -= pct(10);
    }
    Ok(Aliquotas { cbs, ibs_uf, ibs_mun })
}

// ---- a estimativa ------------------------------------------------------------------------------ //

/// Estima o IBS e a CBS da `consulta` que a prévia montou ([consulta_da_dps]). `issqn` é o ISSQN
/// estimado da nota (None: o município não informou a alíquota). `http` (testes) substitui a rede.
pub fn estimar(consulta: &Value, issqn: Option<&str>, http: Option<Http>) -> Res<Value> {
    if consulta["estimar"] != json!(true) {
        return Err(Erro::valor("Esta nota não tem IBS e CBS para estimar."));
    }
    let txt = |k: &str| consulta[k].as_str().unwrap_or("").to_string();
    let (ambiente, competencia, municipio) = (txt("ambiente"), txt("competencia"), txt("municipio"));
    if !matches!(ambiente.as_str(), "1" | "2") {
        return Err(Erro::valor("Ambiente inválido."));
    }
    let Some(c) = classe(&txt("classe")) else {
        return Err(Erro::valor("Classificação tributária fora da tabela."));
    };
    let (a, fonte) = match da_calculadora(&ambiente, &municipio, &competencia, http) {
        Some(a) if ambiente == "1" => (a, "Alíquotas da calculadora oficial da Receita."),
        Some(a) => (a, FONTE_TESTES),
        None => match da_lei(&ambiente, &competencia) {
            Some(x) => x,
            None => {
                return Ok(json!({
                    "estimada": false,
                    "motivo": format!(
                        "A alíquota da CBS para {} ainda não foi publicada. A SEFIN calcula os valores na emissão.",
                        competencia.get(..4).unwrap_or("esta competência")
                    ),
                }));
            }
        },
    };

    let tem_iss = consulta["iss"] == json!(true);
    let iss = if tem_iss { issqn.map(|v| centavos(decimal(v))) } else { Some(Decimal::ZERO) };
    let desconto = decimal(&txt("desconto"));
    let ajustes = decimal(&txt("ajustes"));
    let contribuicoes = decimal(&txt("contribuicoes"));
    let v_serv = decimal(&txt("v_serv"));
    let base = (v_serv - desconto - ajustes - iss.unwrap_or_default() - contribuicoes).max(Decimal::ZERO);

    let mut conta = vec![json!({ "rotulo": "Valor do serviço", "valor": reais(v_serv) })];
    for (rotulo, v) in [
        ("Desconto incondicionado", desconto),
        ("Parcelas fora da base", ajustes),
        ("ISSQN", iss.unwrap_or_default()),
        ("PIS e COFINS", contribuicoes),
    ] {
        if v > Decimal::ZERO {
            conta.push(json!({ "rotulo": rotulo, "valor": format!("− {}", reais(v)) }));
        }
    }

    let mut total = Decimal::ZERO;
    let mut linhas = Vec::new();
    for (id, tributo, aliquota, reducao) in [
        ("cbs", "CBS", a.cbs, Decimal::from(c.reducao_cbs)),
        ("ibs_uf", "IBS estadual", a.ibs_uf, Decimal::from(c.reducao_ibs)),
        ("ibs_mun", "IBS municipal", a.ibs_mun, Decimal::from(c.reducao_ibs)),
    ] {
        let efetiva = aliquota * (Decimal::ONE_HUNDRED - reducao) / Decimal::ONE_HUNDRED;
        let valor = centavos(base * efetiva / Decimal::ONE_HUNDRED);
        total += valor;
        linhas.push(json!({
            "id": id,
            "tributo": tributo,
            "aliquota": aliquota_texto(aliquota),
            "reducao": if reducao.is_zero() { "sem redução".to_string() } else { porcento(reducao) },
            "efetiva": aliquota_texto(efetiva),
            "valor": reais(valor),
            "valor_num": format!("{valor:.2}"),
        }));
    }

    let por_fora = reforma::sem_pis_cofins(&competencia);
    let retido = if consulta["iss_retido"] == json!(true) { iss.unwrap_or_default() } else { Decimal::ZERO };
    let liquido = (decimal(&txt("liquido")) - retido).max(Decimal::ZERO);
    let nota = if por_fora { liquido + total } else { liquido };
    let mut notas = Vec::new();
    if iss.is_none() {
        notas.push(
            "Sem a alíquota do município, o ISSQN não foi descontado da base: os valores da nota saem um pouco menores.",
        );
    }
    notas.push(if por_fora {
        "O IBS e a CBS somam ao valor da nota: o cliente paga o total."
    } else {
        "Até 28/02/2027 o IBS e a CBS só aparecem na nota, sem cobrança: o valor a receber não muda."
    });
    Ok(json!({
        "estimada": true,
        "base": format!("{base:.2}"),
        "base_texto": reais(base),
        "conta": conta,
        "linhas": linhas,
        "total": format!("{total:.2}"),
        "total_texto": reais(total),
        "por_fora": por_fora,
        "liquido_texto": reais(liquido),
        "nota": format!("{nota:.2}"),
        "nota_texto": reais(nota),
        "iss_descontado": iss.is_some(),
        "fonte": fonte,
        "notas": notas,
    }))
}

#[cfg(test)]
#[path = "ibs_cbs_testes.rs"]
mod tests;
