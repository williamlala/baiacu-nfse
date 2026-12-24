//! Parâmetros municipais do ISSQN, pela API do ADN (`/parametrizacao`): a alíquota que o
//! município parametrizou para o serviço na competência. Só informa a prévia: a DPS não leva a
//! alíquota (pAliq) e quem a aplica, na emissão, é a SEFIN Nacional.
//!
//! Caminho (Manual dos Municípios, API, v1.2 de 23/11/2026, item 1.1.2 b):
//! `GET {adn}/parametrizacao/{codigoMunicipio}/{codigoServico}/{competencia}/aliquota`, com o
//! certificado do contribuinte (mTLS). O código do serviço é o cTribNac com pontos e o
//! complemento municipal (`01.07.01.000`; sem cTribMun, `000`) e a competência vai como
//! `AAAA-MM-DD`. A resposta traz `{"aliquotas": {"01.07.01.000": [{"Incidencia", "Aliq",
//! "DtIni", "DtFim"}]}, "mensagem"}`, com `Aliq` em percentual; 404 quando o município não tem
//! alíquota (ou convênio) para o serviço.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};

use crate::cofre::{Http, RespostaHttp};
use crate::danfse_dados::{moeda, municipio, percentual, uf};
use crate::erro::{Erro, Res};
use crate::xml::{self, Elemento};
use crate::{cadastro, registro};

const LOG: &str = "parametros";
/// Quanto tempo vale uma resposta guardada: alíquota achada e "sem alíquota".
const VALE_ACHADA: Duration = Duration::from_secs(6 * 3600);
const VALE_SEM: Duration = Duration::from_secs(3600);
const MAX_GUARDADAS: usize = 500;
const TEMPO: crate::rede::Tempo = crate::rede::Tempo { conectar: 10.0, ler: 20.0 };

// ---- o que consultar, a partir da DPS ---------------------------------------------------------- //

/// Onde o ISSQN do serviço é devido (LC 116/2003, art. 3º).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Local {
    /// Regra geral (caput): o estabelecimento do prestador, que é o município emissor da DPS.
    Prestador,
    /// Incisos II a XIX, XXI e XXII, §§ 1º e 2º: onde o serviço é executado.
    Prestacao,
    /// Inciso XX (17.05, mão de obra): o estabelecimento do tomador.
    Tomador,
}

/// O local de incidência pelo cTribNac (6 dígitos). Os subitens 4.22, 4.23, 5.09, 15.01 e 15.09
/// (incisos XXIII a XXV) ficam na regra geral: o STF julgou inconstitucional a mudança para o
/// domicílio do tomador (ADPF 499, ADI 5835 e 5862, junho de 2023).
pub fn local_de_incidencia(c_trib_nac: &str) -> Local {
    let c: String = c_trib_nac.chars().filter(char::is_ascii_digit).collect();
    let (item, subitem) = (c.get(..2).unwrap_or(""), c.get(..4).unwrap_or(""));
    match (item, subitem) {
        (_, "1705") => Local::Tomador,
        ("12", "1213") => Local::Prestador,
        ("12" | "16" | "20", _) => Local::Prestacao,
        (
            _,
            "0304" | "0305" | "0702" | "0704" | "0705" | "0709" | "0710" | "0711" | "0712" | "0716"
            | "0717" | "0718" | "0719" | "1101" | "1102" | "1104" | "1414" | "1710" | "2201",
        ) => Local::Prestacao,
        _ => Local::Prestador,
    }
}

fn texto_de(e: Option<&Elemento>) -> String {
    e.map(|e| e.textos().concat().trim().to_string()).unwrap_or_default()
}

fn numero(v: &str) -> f64 {
    v.trim().parse::<f64>().ok().filter(|n| n.is_finite()).unwrap_or(0.0)
}

fn digitos(v: &str) -> String {
    v.chars().filter(char::is_ascii_digit).collect()
}

/// "Niterói/RJ", ou o código quando a tabela não conhece o município.
pub fn nome_do_municipio(codigo: &str) -> String {
    let (nome, estado) = municipio(codigo);
    if nome.is_empty() {
        return codigo.to_string();
    }
    let estado = if estado.is_empty() { uf(codigo) } else { estado };
    format!("{nome}/{estado}")
}

fn data_br(iso: &str) -> String {
    match chrono::NaiveDate::parse_from_str(iso.get(..10).unwrap_or(iso), "%Y-%m-%d") {
        Ok(d) => d.format("%d/%m/%Y").to_string(),
        Err(_) => iso.to_string(),
    }
}

fn sem_consulta(motivo: &str) -> Value {
    json!({ "consultar": false, "motivo": motivo })
}

/// O que a prévia pergunta ao ADN para esta DPS, sem rede: município de incidência, código do
/// serviço, competência e base de cálculo estimada. Quando a alíquota do município não se aplica
/// à nota (MEI, imunidade, exportação, não incidência), `consultar` sai falso com o motivo.
/// `cert` é o certificado que a emissão usaria (o próprio ou o do procurador).
pub fn consulta_da_dps(xml_dps: &[u8], cert: &str) -> Value {
    let Ok(raiz) = xml::ler(xml_dps) else {
        return sem_consulta("A DPS não pôde ser lida.");
    };
    let inf = if raiz.nome == "infDPS" { Some(&raiz) } else { raiz.achar("infDPS") };
    let Some(inf) = inf else {
        return sem_consulta("A DPS não pôde ser lida.");
    };
    let t = |caminho: &[&str]| texto_de(inf.achar_caminho(caminho));

    match t(&["valores", "trib", "tribMun", "tribISSQN"]).as_str() {
        "2" => return sem_consulta("Serviço com imunidade do ISSQN: não há alíquota a aplicar."),
        "3" => return sem_consulta("Exportação de serviço: não há ISSQN nesta nota."),
        "4" => return sem_consulta("Não incidência do ISSQN: não há alíquota a aplicar."),
        _ => {}
    }
    let optante = t(&["prest", "regTrib", "opSimpNac"]);
    if optante == "2" {
        return sem_consulta(
            "MEI: o ISSQN é pago em valor fixo no DAS-MEI, então a alíquota do município não entra nesta nota.",
        );
    }
    let apuracao = t(&["prest", "regTrib", "regApTribSN"]);
    let no_simples = optante == "3" && !matches!(apuracao.as_str(), "2" | "3");

    let c_trib_nac = digitos(&t(&["serv", "cServ", "cTribNac"]));
    if c_trib_nac.len() != 6 {
        return sem_consulta("A DPS não tem o código de tributação nacional do serviço.");
    }
    let local = local_de_incidencia(&c_trib_nac);
    let (codigo_municipio, onde) = match local {
        Local::Prestador => (digitos(&t(&["cLocEmi"])), "estabelecimento do prestador"),
        Local::Prestacao => (
            digitos(&t(&["serv", "locPrest", "cLocPrestacao"])),
            "local da prestação (LC 116, art. 3º)",
        ),
        Local::Tomador => (
            digitos(&t(&["toma", "end", "endNac", "cMun"])),
            "estabelecimento do tomador (LC 116, art. 3º)",
        ),
    };
    if codigo_municipio.len() != 7 {
        return sem_consulta(match local {
            Local::Prestacao => "Serviço prestado fora do Brasil ou sem o município da prestação: não há alíquota municipal para consultar.",
            Local::Tomador => "O tomador não tem município no Brasil: não há alíquota municipal para consultar.",
            Local::Prestador => "A DPS não tem o município do prestador.",
        });
    }
    let competencia = t(&["dCompet"]);
    if chrono::NaiveDate::parse_from_str(&competencia, "%Y-%m-%d").is_err() {
        return sem_consulta("A DPS não tem a data de competência.");
    }

    let base_servico = format!(
        "{}.{}.{}",
        &c_trib_nac[..2],
        &c_trib_nac[2..4],
        &c_trib_nac[4..6]
    );
    let c_trib_mun = digitos(&t(&["serv", "cServ", "cTribMun"]));
    let mut servicos = Vec::new();
    if c_trib_mun.len() == 3 && c_trib_mun != "000" {
        servicos.push(format!("{base_servico}.{c_trib_mun}"));
    }
    servicos.push(format!("{base_servico}.000"));

    // Base de cálculo estimada: valor do serviço menos o desconto incondicionado e a
    // dedução/redução (leiaute 1.01: vDedRed; leiaute da NT 009: vAjusteBC).
    let v_serv = numero(&t(&["valores", "vServPrest", "vServ"]));
    let desconto = numero(&t(&["valores", "vDescCondIncond", "vDescIncond"]));
    let mut deducao = numero(&t(&["valores", "vDedRed", "vDR"]))
        + numero(&t(&["valores", "vAjusteBC", "vAjusteBCISSQN"]));
    for p in [["valores", "vDedRed", "pDR"], ["valores", "vAjusteBC", "pAjusteBCISSQN"]] {
        deducao += v_serv * numero(&t(&p)) / 100.0;
    }
    let base = (v_serv - desconto - deducao).max(0.0);

    let mut notas = Vec::new();
    if no_simples {
        notas.push(
            "No Simples Nacional o ISSQN vai no DAS, pela alíquota do Simples; a do município vale para quem apura o ISSQN fora do Simples.",
        );
    }
    match t(&["valores", "trib", "tribMun", "tpRetISSQN"]).as_str() {
        "2" => notas.push("O ISSQN desta nota é retido pelo tomador."),
        "3" => notas.push("O ISSQN desta nota é retido pelo intermediário."),
        _ => {}
    }
    if inf.achar_caminho(&["valores", "trib", "tribMun", "BM"]).is_some() {
        notas.push("A nota informa um benefício municipal: o valor devido pode ser menor.");
    }
    json!({
        "consultar": true,
        "estimar": !no_simples,
        "municipio": codigo_municipio,
        "municipio_texto": nome_do_municipio(&codigo_municipio),
        "local": onde,
        "servicos": servicos,
        "competencia": competencia,
        "competencia_texto": data_br(&competencia),
        "base": format!("{base:.2}"),
        "notas": notas,
        "cert": cert,
    })
}

// ---- a consulta ao ADN ------------------------------------------------------------------------- //

fn rx_servico() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^\d{2}\.\d{2}\.\d{2}\.\d{3}$").unwrap())
}

struct Guardada {
    quando: Instant,
    vale: Duration,
    resposta: Value,
}

fn guardadas() -> &'static Mutex<HashMap<String, Guardada>> {
    static G: OnceLock<Mutex<HashMap<String, Guardada>>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Esquece as respostas guardadas (testes e troca de endpoints).
pub fn esquecer() {
    if let Ok(mut g) = guardadas().lock() {
        g.clear();
    }
}

fn guardar(chave: String, resposta: &Value, vale: Duration) {
    let Ok(mut g) = guardadas().lock() else { return };
    if g.len() >= MAX_GUARDADAS {
        g.retain(|_, x| x.quando.elapsed() < x.vale);
        if g.len() >= MAX_GUARDADAS {
            g.clear();
        }
    }
    g.insert(chave, Guardada { quando: Instant::now(), vale, resposta: resposta.clone() });
}

fn guardada(chave: &str) -> Option<Value> {
    let g = guardadas().lock().ok()?;
    g.get(chave).filter(|x| x.quando.elapsed() < x.vale).map(|x| x.resposta.clone())
}

fn erro(msg: impl Into<String>) -> Erro {
    Erro::valor(msg)
}

/// A mensagem do ADN, numa linha e curta, para mostrar ao usuário.
fn mensagem_do_adn(corpo: &[u8]) -> String {
    let v: Value = serde_json::from_slice(corpo).unwrap_or(Value::Null);
    let bruta = match v.get("mensagem").and_then(Value::as_str) {
        Some(m) => m.to_string(),
        None => v.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
    };
    let linha = bruta.split_whitespace().collect::<Vec<_>>().join(" ");
    if linha.chars().count() > 240 {
        format!("{}…", linha.chars().take(240).collect::<String>())
    } else {
        linha
    }
}

/// A alíquota vigente na competência, entre as devolvidas para o código pedido (ou, se o ADN
/// devolver outra chave, as de qualquer chave).
fn escolher(corpo: &Value, servico: &str, competencia: &str) -> Option<(String, Value)> {
    let mapa = corpo.get("aliquotas")?.as_object()?;
    let listas: Vec<(&String, &Value)> = match mapa.get_key_value(servico) {
        Some(par) => vec![par],
        None => mapa.iter().collect(),
    };
    let dia = |v: &Value| -> String {
        v.as_str().and_then(|s| s.get(..10)).unwrap_or("").to_string()
    };
    for (chave, lista) in listas {
        let Some(itens) = lista.as_array() else { continue };
        let vigente = itens.iter().find(|a| {
            let ini = dia(&a["DtIni"]);
            let fim = dia(&a["DtFim"]);
            a["Aliq"].as_f64().is_some()
                && (ini.is_empty() || ini.as_str() <= competencia)
                && (fim.is_empty() || competencia <= fim.as_str())
        });
        if let Some(a) = vigente {
            return Some((chave.clone(), a.clone()));
        }
    }
    None
}

fn transporte(prestador: &str, cert: &str) -> Res<crate::rede::Sessao> {
    let cert = if cert.trim().is_empty() { cadastro::active_cert(prestador)? } else { cert.trim().to_string() };
    if cert.is_empty() {
        return Err(erro(
            "Este prestador não tem certificado digital. Importe o .pfx em Configurações > Certificado para consultar a alíquota do município.",
        ));
    }
    let material = cadastro::material_do_prestador(prestador, Some(&cert))?.ok_or_else(|| {
        erro("A senha do certificado não está gravada. Atualize o certificado em Configurações > Certificado.")
    })?;
    crate::rede::Sessao::nova(Some(&material), TEMPO, "BaiacuNFSe-Parametros/1.0", false)
}

/// Consulta a alíquota do ISSQN no ADN para a `consulta` que a prévia montou
/// ([consulta_da_dps]). Devolve `encontrada` com a alíquota, a vigência e o ISSQN estimado, ou
/// `encontrada: false` com a mensagem do ADN quando o município não tem alíquota para o serviço.
/// Erro (mensagem para o usuário) em certificado recusado, ADN fora ou falta de rede.
/// `http` (testes) substitui a conexão real.
pub fn aliquota(prestador: &str, ambiente: &str, consulta: &Value, http: Option<Http>) -> Res<Value> {
    if !matches!(ambiente, "1" | "2") {
        return Err(erro("Ambiente inválido."));
    }
    if consulta["consultar"] != json!(true) {
        return Err(erro("Esta nota não tem alíquota municipal para consultar."));
    }
    let municipio = consulta["municipio"].as_str().unwrap_or("");
    let competencia = consulta["competencia"].as_str().unwrap_or("");
    let servicos: Vec<&str> = consulta["servicos"]
        .as_array()
        .map(|l| l.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if municipio.len() != 7
        || !municipio.chars().all(|c| c.is_ascii_digit())
        || chrono::NaiveDate::parse_from_str(competencia, "%Y-%m-%d").is_err()
        || servicos.is_empty()
        || servicos.len() > 2
        || !servicos.iter().all(|s| rx_servico().is_match(s))
    {
        return Err(erro("Consulta de alíquota inválida."));
    }
    let base = numero(consulta["base"].as_str().unwrap_or(""));
    let estimar = consulta["estimar"] != json!(false);
    let chave = format!("{ambiente}|{municipio}|{}|{competencia}", servicos.join(","));

    let resposta = match guardada(&chave) {
        Some(r) => {
            registro::info(LOG, &format!(
                "Alíquota do ISSQN de {municipio} ({}) em {competencia}: resposta guardada.",
                servicos.join(", ")
            ));
            r
        }
        None => {
            let r = perguntar(prestador, ambiente, consulta, municipio, competencia, &servicos, http)?;
            let vale = if r["encontrada"] == json!(true) { VALE_ACHADA } else { VALE_SEM };
            guardar(chave, &r, vale);
            r
        }
    };

    // O que depende da nota (base e estimativa) é refeito a cada prévia; o resto vem do ADN.
    let mut r = resposta;
    r["municipio_texto"] = json!(nome_do_municipio(municipio));
    r["competencia_texto"] = json!(data_br(competencia));
    if let Some(aliq) = r["aliquota"].as_f64() {
        r["base_texto"] = json!(moeda(&format!("{base:.2}")));
        r["estimar"] = json!(estimar);
        if estimar {
            let issqn = (base * aliq).round() / 100.0;
            r["issqn_texto"] = json!(moeda(&format!("{issqn:.2}")));
            r["issqn"] = json!(format!("{issqn:.2}"));
        }
    }
    Ok(r)
}

fn perguntar(
    prestador: &str,
    ambiente: &str,
    consulta: &Value,
    municipio: &str,
    competencia: &str,
    servicos: &[&str],
    http: Option<Http>,
) -> Res<Value> {
    let base_url = crate::cofre::base_adn(ambiente);
    let sessao = match http {
        Some(_) => None,
        None => Some(transporte(prestador, consulta["cert"].as_str().unwrap_or(""))?),
    };
    let buscar = |url: &str| -> Res<RespostaHttp> {
        match (http, &sessao) {
            (Some(h), _) => h(url),
            (None, Some(s)) => {
                // A conexão reaproveitada da consulta anterior pode ter sido fechada pelo ADN
                // nesse meio-tempo. O GET não muda nada lá: vale uma segunda tentativa.
                let cabecalhos = [("Accept", "application/json")];
                let r = match s.get(url, &cabecalhos) {
                    Err(e) if e.tipo == "ConnectionError" => s.get(url, &cabecalhos)?,
                    r => r?,
                };
                Ok((r.status, r.cabecalhos, r.corpo))
            }
            (None, None) => Err(erro("Sem conexão com o ADN.")),
        }
    };
    let mut sem = String::new();
    for servico in servicos {
        let url = format!("{base_url}/parametrizacao/{municipio}/{servico}/{competencia}/aliquota");
        let (status, _, corpo) = match buscar(&url) {
            Ok(r) => r,
            Err(e) if crate::rede::erro_de_rede(&e) || e.do_sistema() => {
                registro::aviso(LOG, &format!("Alíquota do ISSQN de {municipio} ({servico}): sem resposta do ADN ({}).", e.tipo));
                return Err(erro("O ADN não respondeu à consulta da alíquota. Confira a internet e tente de novo."));
            }
            Err(e) => return Err(e),
        };
        registro::info(LOG, &format!(
            "Alíquota do ISSQN de {municipio} ({servico}) em {competencia}: HTTP {status}."
        ));
        match status {
            200 => {
                let v: Value = serde_json::from_slice(&corpo).unwrap_or(Value::Null);
                if let Some((chave, a)) = escolher(&v, servico, competencia) {
                    let aliq = a["Aliq"].as_f64().unwrap_or(0.0);
                    let ini = a["DtIni"].as_str().unwrap_or("");
                    let fim = a["DtFim"].as_str().unwrap_or("");
                    let vigencia = match (ini.is_empty(), fim.is_empty()) {
                        (false, true) => format!("desde {}", data_br(ini)),
                        (false, false) => format!("de {} a {}", data_br(ini), data_br(fim)),
                        (true, false) => format!("até {}", data_br(fim)),
                        (true, true) => String::new(),
                    };
                    return Ok(json!({
                        "encontrada": true,
                        "aliquota": aliq,
                        "aliquota_texto": percentual(&format!("{aliq:.2}")),
                        "servico": chave,
                        "incidencia": a["Incidencia"].as_str().unwrap_or(""),
                        "vigencia": vigencia,
                        "mensagem": mensagem_do_adn(&corpo),
                    }));
                }
                if sem.is_empty() {
                    sem = mensagem_do_adn(&corpo);
                }
            }
            404 => {
                if sem.is_empty() {
                    sem = mensagem_do_adn(&corpo);
                }
            }
            400 => {
                let m = mensagem_do_adn(&corpo);
                return Err(erro(if m.is_empty() {
                    "O ADN recusou a consulta da alíquota.".to_string()
                } else {
                    format!("O ADN recusou a consulta da alíquota: {m}")
                }));
            }
            401 | 403 => {
                return Err(erro(
                    "O ADN recusou o certificado ao consultar a alíquota. Confira o certificado em Configurações > Certificado.",
                ));
            }
            429 => {
                return Err(erro("O ADN pediu um intervalo entre as consultas. Tente de novo em alguns minutos."));
            }
            _ => {
                return Err(erro(format!(
                    "O ADN não conseguiu responder à consulta da alíquota (HTTP {status}). Tente de novo mais tarde."
                )));
            }
        }
    }
    Ok(json!({
        "encontrada": false,
        "servico": servicos.last().copied().unwrap_or(""),
        "mensagem": sem,
    }))
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::cell::RefCell;

    fn dps(trechos: &str) -> Vec<u8> {
        format!(
            r#"<DPS xmlns="http://www.sped.fazenda.gov.br/nfse"><infDPS Id="x"><dCompet>2026-12-01</dCompet><cLocEmi>3303302</cLocEmi>{trechos}</infDPS></DPS>"#
        )
        .into_bytes()
    }

    const PREST_NORMAL: &str = "<prest><regTrib><opSimpNac>1</opSimpNac></regTrib></prest>";
    const VALORES: &str = "<valores><vServPrest><vServ>1000.00</vServ></vServPrest><vDescCondIncond><vDescIncond>100.00</vDescIncond></vDescCondIncond><trib><tribMun><tribISSQN>1</tribISSQN><tpRetISSQN>1</tpRetISSQN></tribMun></trib></valores>";

    #[test]
    fn local_pela_lc116() {
        assert_eq!(local_de_incidencia("010701"), Local::Prestador);
        assert_eq!(local_de_incidencia("070201"), Local::Prestacao);
        assert_eq!(local_de_incidencia("120101"), Local::Prestacao);
        assert_eq!(local_de_incidencia("121301"), Local::Prestador);
        assert_eq!(local_de_incidencia("160201"), Local::Prestacao);
        assert_eq!(local_de_incidencia("200101"), Local::Prestacao);
        assert_eq!(local_de_incidencia("170501"), Local::Tomador);
        // XXIII a XXV: inconstitucionais (STF), ficam na regra geral.
        for c in ["042201", "042301", "050901", "150101", "150901"] {
            assert_eq!(local_de_incidencia(c), Local::Prestador, "{c}");
        }
    }

    #[test]
    fn consulta_montada_da_dps() {
        let serv = "<serv><locPrest><cLocPrestacao>3304557</cLocPrestacao></locPrest><cServ><cTribNac>010701</cTribNac><cTribMun>001</cTribMun></cServ></serv>";
        let c = consulta_da_dps(&dps(&format!("{PREST_NORMAL}{serv}{VALORES}")), "CERT");
        assert_eq!(c["consultar"], json!(true), "{c}");
        assert_eq!(c["municipio"], json!("3303302"));
        assert_eq!(c["servicos"], json!(["01.07.01.001", "01.07.01.000"]));
        assert_eq!(c["competencia"], json!("2026-12-01"));
        assert_eq!(c["competencia_texto"], json!("01/12/2026"));
        assert_eq!(c["base"], json!("900.00"));
        assert_eq!(c["estimar"], json!(true));
        assert_eq!(c["cert"], json!("CERT"));

        // Obra (7.02): o município da prestação.
        let obra = "<serv><locPrest><cLocPrestacao>3304557</cLocPrestacao></locPrest><cServ><cTribNac>070201</cTribNac></cServ></serv>";
        let c = consulta_da_dps(&dps(&format!("{PREST_NORMAL}{obra}{VALORES}")), "");
        assert_eq!(c["municipio"], json!("3304557"));
        assert_eq!(c["servicos"], json!(["07.02.01.000"]));
        // Obra no exterior: nada a consultar.
        let fora = "<serv><locPrest><cPaisPrestacao>US</cPaisPrestacao></locPrest><cServ><cTribNac>070201</cTribNac></cServ></serv>";
        assert_eq!(consulta_da_dps(&dps(&format!("{PREST_NORMAL}{fora}{VALORES}")), "")["consultar"], json!(false));
        // Mão de obra (17.05): o município do tomador.
        let mao = "<toma><end><endNac><cMun>3550308</cMun></endNac></end></toma><serv><cServ><cTribNac>170501</cTribNac></cServ></serv>";
        assert_eq!(consulta_da_dps(&dps(&format!("{PREST_NORMAL}{mao}{VALORES}")), "")["municipio"], json!("3550308"));
    }

    #[test]
    fn quando_nao_ha_o_que_consultar() {
        let serv = "<serv><cServ><cTribNac>010701</cTribNac></cServ></serv>";
        let mei = "<prest><regTrib><opSimpNac>2</opSimpNac></regTrib></prest>";
        let c = consulta_da_dps(&dps(&format!("{mei}{serv}{VALORES}")), "");
        assert_eq!(c["consultar"], json!(false));
        assert!(c["motivo"].as_str().unwrap().starts_with("MEI"));
        for (trib, inicio) in [("2", "Serviço com imunidade"), ("3", "Exportação"), ("4", "Não incidência")] {
            let v = VALORES.replace("<tribISSQN>1</tribISSQN>", &format!("<tribISSQN>{trib}</tribISSQN>"));
            let c = consulta_da_dps(&dps(&format!("{PREST_NORMAL}{serv}{v}")), "");
            assert!(c["motivo"].as_str().unwrap().starts_with(inicio), "{c}");
        }
        // Simples (ISSQN no DAS): consulta, mas sem estimar o valor, com a nota.
        let sn = "<prest><regTrib><opSimpNac>3</opSimpNac><regApTribSN>1</regApTribSN></regTrib></prest>";
        let c = consulta_da_dps(&dps(&format!("{sn}{serv}{VALORES}")), "");
        assert_eq!((c["consultar"].clone(), c["estimar"].clone()), (json!(true), json!(false)));
        assert!(c["notas"][0].as_str().unwrap().contains("Simples"));
        // Simples com o ISSQN por fora (sublimite): estima.
        let fora = sn.replace("<regApTribSN>1<", "<regApTribSN>2<");
        assert_eq!(consulta_da_dps(&dps(&format!("{fora}{serv}{VALORES}")), "")["estimar"], json!(true));
        assert_eq!(consulta_da_dps(b"<x/>", "")["consultar"], json!(false));
    }

    /// Um ADN de mentira: devolve as respostas na ordem e anota as URLs.
    fn adn<'a>(
        respostas: &'a RefCell<Vec<(u16, &'static str)>>,
        urls: &'a RefCell<Vec<String>>,
    ) -> impl Fn(&str) -> Res<RespostaHttp> + 'a {
        move |url: &str| {
            urls.borrow_mut().push(url.to_string());
            let (status, corpo) = respostas.borrow_mut().remove(0);
            Ok((status, Vec::new(), corpo.as_bytes().to_vec()))
        }
    }

    fn consulta(municipio: &str, servicos: &[&str]) -> Value {
        json!({"consultar": true, "estimar": true, "municipio": municipio, "servicos": servicos,
               "competencia": "2026-12-01", "base": "900.00", "cert": ""})
    }

    #[test]
    fn aliquota_achada_e_guardada() {
        let respostas = RefCell::new(vec![
            (404, r#"{"aliquotas":null,"mensagem":"Nenhuma alíquota encontrada."}"#),
            (200, r#"{"aliquotas":{"01.07.01.000":[{"Incidencia":"SIM","Aliq":2.0,"DtIni":"2020-01-01T00:00:00","DtFim":"2022-12-31T00:00:00"},{"Incidencia":"SIM","Aliq":5.0,"DtIni":"2023-01-02T00:00:00","DtFim":null}]},"mensagem":"Alíquotas recuperadas com sucesso."}"#),
        ]);
        let urls = RefCell::new(Vec::new());
        let f = adn(&respostas, &urls);
        let c = consulta("3303302", &["01.07.01.001", "01.07.01.000"]);
        let r = aliquota("11222333000181", "2", &c, Some(&f)).unwrap();
        assert_eq!(r["encontrada"], json!(true), "{r}");
        assert_eq!(r["aliquota"], json!(5.0));
        assert_eq!(r["aliquota_texto"], json!("5,00%"));
        assert_eq!(r["servico"], json!("01.07.01.000"));
        assert_eq!(r["vigencia"], json!("desde 02/01/2023"));
        assert_eq!(r["issqn_texto"], json!("R$ 45,00"));
        assert_eq!(r["base_texto"], json!("R$ 900,00"));
        assert_eq!(r["municipio_texto"], json!("Niterói/RJ"));
        assert_eq!(
            urls.borrow().as_slice(),
            [
                "https://adn.producaorestrita.nfse.gov.br/parametrizacao/3303302/01.07.01.001/2026-12-01/aliquota",
                "https://adn.producaorestrita.nfse.gov.br/parametrizacao/3303302/01.07.01.000/2026-12-01/aliquota",
            ]
        );
        // Guardada: a segunda prévia não vai ao ADN, mas refaz a estimativa com a base nova.
        let mut outra = c.clone();
        outra["base"] = json!("2000.00");
        let r = aliquota("11222333000181", "2", &outra, Some(&f)).unwrap();
        assert_eq!((r["issqn_texto"].clone(), urls.borrow().len()), (json!("R$ 100,00"), 2));
        // Outro ambiente não usa a resposta guardada.
        respostas.borrow_mut().push((404, r#"{"aliquotas":null,"mensagem":"Sem convênio."}"#));
        let r = aliquota("11222333000181", "1", &consulta("3303302", &["01.07.01.000"]), Some(&f)).unwrap();
        assert_eq!(r["encontrada"], json!(false));
        assert_eq!(r["mensagem"], json!("Sem convênio."));
        assert!(urls.borrow()[2].starts_with("https://adn.nfse.gov.br/parametrizacao/"));
    }

    #[test]
    fn recusas_e_falhas() {
        let urls = RefCell::new(Vec::new());
        for (status, corpo, trecho) in [
            (400, r#"{"aliquotas":null,"mensagem":"Chamada mal formada. O código do serviço deve ser composto por nove dígitos."}"#, "recusou a consulta da alíquota: Chamada mal formada"),
            (403, "", "recusou o certificado"),
            (429, "", "intervalo entre as consultas"),
            (503, "<html>", "HTTP 503"),
        ] {
            let respostas = RefCell::new(vec![(status, corpo)]);
            let f = adn(&respostas, &urls);
            let e = aliquota("11222333000181", "2", &consulta("4106902", &["01.07.01.000"]), Some(&f)).unwrap_err();
            assert!(e.msg.contains(trecho), "{status}: {}", e.msg);
        }
        // Falha não fica guardada: a próxima tentativa vai ao ADN.
        assert_eq!(urls.borrow().len(), 4);
        // Sem rede.
        let sem_rede = |_: &str| -> Res<RespostaHttp> { Err(Erro::novo("ConnectionError", "recusada")) };
        let e = aliquota("11222333000181", "2", &consulta("4106902", &["01.07.01.000"]), Some(&sem_rede)).unwrap_err();
        assert!(e.msg.contains("não respondeu"), "{}", e.msg);
    }

    #[test]
    fn consulta_invalida_nao_vai_ao_adn() {
        let nunca = |_: &str| -> Res<RespostaHttp> { panic!("não devia consultar") };
        for c in [
            json!({"consultar": false}),
            json!({"consultar": true, "municipio": "33033", "servicos": ["01.07.01.000"], "competencia": "2026-12-01"}),
            json!({"consultar": true, "municipio": "3303302", "servicos": ["01.07.01.000/../x"], "competencia": "2026-12-01"}),
            json!({"consultar": true, "municipio": "3303302", "servicos": ["010701"], "competencia": "2026-12-01"}),
            json!({"consultar": true, "municipio": "3303302", "servicos": ["01.07.01.000"], "competencia": "12-01-2026"}),
            json!({"consultar": true, "municipio": "3303302", "servicos": [], "competencia": "2026-12-01"}),
        ] {
            assert!(aliquota("11222333000181", "2", &c, Some(&nunca)).is_err(), "{c}");
        }
        assert!(aliquota("11222333000181", "3", &consulta("3303302", &["01.07.01.000"]), Some(&nunca)).is_err());
    }
}
