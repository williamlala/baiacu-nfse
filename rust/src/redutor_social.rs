//! Redutor social da locação residencial (parcela 04 fora da base do IBS/CBS).
//!
//! Regra (LC 214/2025, art. 260; Decreto 12.955/2026, arts. 377, 381 a 383; Ato Conjunto
//! RFB/CGIBS nº 13, de 14/12/2026):
//!
//! - R$ 600,00 **por imóvel e por mês**, até o limite da base de cálculo. Não é por cliente: cada
//!   unidade autônoma (e cada fração ideal) é um imóvel. Duas notas do mesmo imóvel no mesmo mês
//!   dividem um redutor só.
//! - Atualizado todo mês pelo IPCA (Ato 13, art. 2º): o valor do mês V é o do mês anterior vezes a
//!   variação do IPCA publicada pelo IBGE até o último dia útil antes de V, ou seja, a do mês V-2.
//!   O IPCA de janeiro de 2025 entra só pelos dias de 16/01 (publicação da LC) ao fim do mês
//!   (§ 4º): 16 de 31 dias. Fevereiro de 2025 vale R$ 600,00 e março é o primeiro reajuste.
//! - Sem o IPCA publicado a tempo, vale como índice provisório a média simples das últimas 12
//!   variações (art. 3º). O valor provisório vale para os documentos do mês (§ 1º) e a diferença
//!   é compensada no reajuste seguinte (§ 2º); os documentos de ajuste ficam com o contribuinte.
//! - A RFB e o CGIBS publicam o valor de cada mês até o último dia útil do mês anterior (art. 4º),
//!   sem API. O valor oficial digitado na tela prevalece sobre o calculado e é a base do mês
//!   seguinte. O Ato não diz como arredondar: o cálculo arredonda cada mês para centavos.
//!
//! Copropriedade: cada nota informa o redutor INTEIRO do imóvel e a SEFIN aplica o percentual do
//! coproprietário (vCalcAjusteBCLocImoveis). O que já foi usado é medido em "parte" (valor × %),
//! para continuar certo se o percentual mudar de uma nota para outra.
//!
//! O IPCA vem do IBGE (SIDRA, tabela 1737, variável 63) e, se ele falhar, do Banco Central (SGS
//! 433, a mesma série). Fica em `logs/tabelas/redutor_social.json`, que só o serviço de dados
//! grava; o que veio embutido no programa vale até a primeira consulta.
use std::{
    collections::BTreeMap,
    str::FromStr,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use chrono::{Local, NaiveDateTime};
use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::{Value, json};

use crate::{
    erro::{Erro, Res},
    ini::Ini,
    leiaute, registro,
};

const ARQUIVO: &str = "redutor_social.json";
/// O valor da lei, em vigor a partir de 16/01/2025.
const VALOR_INICIAL: Decimal = Decimal::from_parts(60000, 0, 0, false, 2);
const PRIMEIRO_MES: &str = "2025-01";
/// Janeiro de 2025 entra por 16 dos 31 dias (16/01 a 31/01).
const DIAS_JAN_2025: i64 = 16;
/// Quantos meses a tela mostra.
pub const HISTORICO: usize = 10;
/// Consulta automática ao IBGE no máximo a cada tantas horas.
const INTERVALO_H: i64 = 12;
/// Na emissão, sem o IPCA do mês: tenta de novo no máximo a cada tantos minutos.
const INTERVALO_EMISSAO_MIN: i64 = 10;
/// Quantos meses antes do vencimento uma nota do mesmo aluguel ainda é procurada no Cofre.
const MESES_ANTES: u32 = 6;

const HOSTS: [&str; 2] = ["apisidra.ibge.gov.br", "api.bcb.gov.br"];
const FONTE_IBGE: &str = "IBGE (SIDRA, tabela 1737)";
const FONTE_BCB: &str = "Banco Central (SGS 433, IPCA do IBGE)";

/// IPCA mensal (%) já publicado quando esta versão saiu (IBGE, tabela 1737). A consulta completa
/// e corrige.
const IPCA_EMBUTIDO: &[(&str, &str)] = &[
    ("2024-12", "0.52"),
    ("2025-01", "0.16"),
    ("2025-02", "1.31"),
    ("2025-03", "0.56"),
    ("2025-04", "0.43"),
    ("2025-05", "0.26"),
    ("2025-06", "0.24"),
    ("2025-07", "0.26"),
    ("2025-08", "-0.11"),
    ("2025-09", "0.48"),
    ("2025-10", "0.09"),
    ("2025-11", "0.18"),
    ("2025-12", "0.33"),
    ("2026-01", "0.33"),
    ("2026-02", "0.70"),
    ("2026-03", "0.88"),
    ("2026-04", "0.67"),
    ("2026-05", "0.58"),
    ("2026-06", "0.16"),
    ("2026-07", "0.07"),
    ("2026-08", "-0.32"),
    ("2026-09", "0.82"),
    ("2026-10", "0.14"),
    ("2026-11", "0.36"),
];

/// Uma atualização por vez (botão, rodada automática, emissão).
static TRAVA: Mutex<()> = Mutex::new(());
static EM_SEGUNDO_PLANO: AtomicBool = AtomicBool::new(false);

// ------------------------------------------------------------------------------------------- //
// Meses
// ------------------------------------------------------------------------------------------- //
/// "AAAA-MM" de uma data ISO (ou do próprio mês).
fn mes_de(data: &str) -> Option<String> {
    let d = data.trim();
    let m = d.get(..7)?;
    let ok = m.len() == 7
        && m.as_bytes()[4] == b'-'
        && m[..4].bytes().all(|b| b.is_ascii_digit())
        && m[5..].bytes().all(|b| b.is_ascii_digit())
        && (1..=12).contains(&m[5..].parse::<u32>().ok()?);
    ok.then(|| m.to_owned())
}

fn somar_meses(mes: &str, n: i32) -> String {
    let ano: i32 = mes[..4].parse().unwrap_or(2025);
    let m: i32 = mes[5..7].parse().unwrap_or(1);
    let total = ano * 12 + (m - 1) + n;
    format!("{:04}-{:02}", total.div_euclid(12), total.rem_euclid(12) + 1)
}

fn mes_atual() -> String {
    mes_de(&crate::catalogo::hoje()).unwrap_or_else(|| Local::now().format("%Y-%m").to_string())
}

fn decimal(v: &str) -> Option<Decimal> {
    Decimal::from_str(v.trim().replace(',', ".").as_str()).ok()
}

fn centavos(v: Decimal) -> Decimal {
    v.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn texto_valor(v: Decimal) -> String {
    format!("{:.2}", centavos(v))
}

// ------------------------------------------------------------------------------------------- //
// Estado gravado
// ------------------------------------------------------------------------------------------- //
#[derive(Debug, Clone, Default)]
struct Estado {
    ipca: BTreeMap<String, Decimal>,
    fonte: String,
    consultado_em: String,
    tentativa_em: String,
    ultimo_erro: String,
    /// Valor publicado pela RFB/CGIBS, digitado na tela.
    oficiais: BTreeMap<String, Decimal>,
    /// Valor provisório que valeu no mês (art. 3º, § 1º), com o índice estimado.
    provisorios: BTreeMap<String, (Decimal, Decimal)>,
}

impl Estado {
    fn embutido() -> Estado {
        Estado {
            ipca: IPCA_EMBUTIDO
                .iter()
                .filter_map(|(m, v)| Some(((*m).to_owned(), decimal(v)?)))
                .collect(),
            fonte: "embutido no programa".into(),
            ..Default::default()
        }
    }

    fn de_json(v: &Value) -> Estado {
        let mut e = Estado::embutido();
        let mapa = |chave: &str| -> BTreeMap<String, Decimal> {
            v[chave]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(m, x)| Some((mes_de(m)?, decimal(x.as_str()?)?)))
                .collect()
        };
        e.ipca.extend(mapa("ipca"));
        e.oficiais = mapa("oficiais");
        e.provisorios = v["provisorios"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(m, x)| {
                Some((mes_de(m)?, (decimal(x["valor"].as_str()?)?, decimal(x["ipca"].as_str()?)?)))
            })
            .collect();
        let texto = |chave: &str| v[chave].as_str().unwrap_or_default().to_owned();
        if v["ipca"].is_object() {
            e.fonte = texto("fonte");
        }
        e.consultado_em = texto("consultado_em");
        e.tentativa_em = texto("tentativa_em");
        e.ultimo_erro = texto("ultimo_erro");
        e
    }

    fn para_json(&self) -> Value {
        let mapa = |m: &BTreeMap<String, Decimal>| -> Value {
            m.iter().map(|(k, v)| (k.clone(), json!(v.normalize().to_string()))).collect()
        };
        json!({
            "versao": 1,
            "ipca": mapa(&self.ipca),
            "fonte": self.fonte,
            "consultado_em": self.consultado_em,
            "tentativa_em": self.tentativa_em,
            "ultimo_erro": self.ultimo_erro,
            "oficiais": mapa(&self.oficiais),
            "provisorios": self.provisorios.iter().map(|(k, (v, i))| {
                (k.clone(), json!({"valor": texto_valor(*v), "ipca": i.normalize().to_string()}))
            }).collect::<serde_json::Map<_, _>>(),
        })
    }
}

fn ler() -> Estado {
    let caminho = crate::catalogo::pasta_tabelas().join(ARQUIVO);
    match std::fs::read(&caminho) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) => Estado::de_json(&v),
            Err(e) => {
                registro::aviso("redutor", &format!("{ARQUIVO} ilegível ({e}): usando o IPCA embutido."));
                Estado::embutido()
            }
        },
        Err(_) => Estado::embutido(),
    }
}

fn gravar(e: &Estado) -> Res<()> {
    crate::catalogo::gravar_json(ARQUIVO, &e.para_json(), true)
}

fn agora() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn horas_desde(quando: &str) -> Option<i64> {
    let t = NaiveDateTime::parse_from_str(quando, "%Y-%m-%dT%H:%M:%S").ok()?;
    Some((Local::now().naive_local() - t).num_minutes() / 60)
}

fn minutos_desde(quando: &str) -> Option<i64> {
    let t = NaiveDateTime::parse_from_str(quando, "%Y-%m-%dT%H:%M:%S").ok()?;
    Some((Local::now().naive_local() - t).num_minutes())
}

// ------------------------------------------------------------------------------------------- //
// Cálculo
// ------------------------------------------------------------------------------------------- //
/// O redutor de um mês de vigência.
#[derive(Debug, Clone, PartialEq)]
pub struct Mes {
    /// AAAA-MM de vigência.
    pub mes: String,
    /// O que vale nas notas do mês: o oficial, o provisório que valeu ou o calculado.
    pub valor: Decimal,
    /// O que o cálculo dá (com o IPCA de hoje).
    pub calculado: Decimal,
    pub oficial: Option<Decimal>,
    /// O mês do IPCA aplicado (V-2); vazio nos meses sem reajuste.
    pub ipca_mes: String,
    /// A variação aplicada (%); no provisório, a média estimada.
    pub ipca: Option<Decimal>,
    /// O IPCA do mês ainda não saiu (art. 3º): valor provisório.
    pub provisorio: bool,
    /// Janeiro de 2025 aplicado só pelos dias desde 16/01.
    pub proporcional: bool,
}

/// A média simples das últimas 12 variações publicadas até `ate` (inclusive).
fn media_12(ipca: &BTreeMap<String, Decimal>, ate: &str) -> Option<Decimal> {
    let ultimas: Vec<Decimal> = ipca.range(..=ate.to_owned()).rev().take(12).map(|(_, v)| *v).collect();
    (ultimas.len() == 12).then(|| ultimas.iter().sum::<Decimal>() / Decimal::from(12))
}

/// Os meses de PRIMEIRO_MES até `ate` (inclusive).
fn calcular(e: &Estado, ate: &str) -> Vec<Mes> {
    let mut meses: Vec<Mes> = Vec::new();
    let mut mes = PRIMEIRO_MES.to_owned();
    // A base do reajuste: o valor oficial do mês anterior ou o calculado com o IPCA real.
    let mut base = VALOR_INICIAL;
    while mes.as_str() <= ate {
        let referencia = somar_meses(&mes, -2);
        let (calculado, ipca_mes, ipca, provisorio, proporcional) = if mes.as_str() <= "2025-02" {
            (VALOR_INICIAL, String::new(), None, false, false)
        } else {
            let (indice, provisorio) = match e.ipca.get(&referencia) {
                Some(v) => (Some(*v), false),
                None => (media_12(&e.ipca, &referencia), true),
            };
            let proporcional = referencia == PRIMEIRO_MES;
            let fator = indice.map_or(Decimal::ZERO, |i| {
                let i = if proporcional {
                    i * Decimal::from(DIAS_JAN_2025) / Decimal::from(31)
                } else {
                    i
                };
                i / Decimal::ONE_HUNDRED
            });
            (centavos(base * (Decimal::ONE + fator)), referencia, indice, provisorio, proporcional)
        };
        let oficial = e.oficiais.get(&mes).copied();
        let valor = oficial
            .or_else(|| e.provisorios.get(&mes).map(|(v, _)| *v))
            .unwrap_or(calculado);
        base = oficial.unwrap_or(calculado);
        meses.push(Mes { mes: mes.clone(), valor, calculado, oficial, ipca_mes, ipca, provisorio, proporcional });
        mes = somar_meses(&mes, 1);
    }
    meses
}

/// O último mês que a tabela mostra: o seguinte ao atual, se o IPCA dele já saiu; senão, o atual.
fn ultimo_mes(e: &Estado) -> String {
    let atual = mes_atual();
    let seguinte = somar_meses(&atual, 1);
    if e.ipca.contains_key(&somar_meses(&seguinte, -2)) || e.oficiais.contains_key(&seguinte) {
        seguinte
    } else {
        atual
    }
}

/// O redutor de um mês (AAAA-MM). Antes de 2025 não existe.
fn do_mes(e: &Estado, mes: &str) -> Option<Mes> {
    if mes < PRIMEIRO_MES {
        return None;
    }
    calcular(e, mes).pop()
}

fn mes_json(m: &Mes) -> Value {
    json!({
        "mes": m.mes,
        "valor": texto_valor(m.valor),
        "calculado": texto_valor(m.calculado),
        "oficial": m.oficial.map(texto_valor),
        "ipca_mes": m.ipca_mes,
        "ipca": m.ipca.map(|i| centavos(i).normalize().to_string()),
        "provisorio": m.provisorio && m.oficial.is_none(),
        "proporcional": m.proporcional,
    })
}

// ------------------------------------------------------------------------------------------- //
// Consulta ao IBGE e ao Banco Central
// ------------------------------------------------------------------------------------------- //
fn conferir_host(url: &str) -> Res<()> {
    let resto = url.strip_prefix("https://").unwrap_or("");
    let host = resto.split(['/', '?', ':']).next().unwrap_or("").to_ascii_lowercase();
    if HOSTS.contains(&host.as_str()) {
        Ok(())
    } else {
        Err(Erro::valor(format!("Endereço fora do IBGE e do Banco Central recusado: {url}")))
    }
}

fn baixar(url: &str) -> Res<Vec<u8>> {
    conferir_host(url)?;
    let s = crate::rede::Sessao::nova(
        None,
        crate::rede::Tempo { conectar: 10.0, ler: 30.0 },
        "Baiacu-NFS-e (tabelas)",
        false,
    )?;
    let r = s.get_ate(url, &[("Accept", "application/json")], 512 * 1024)?;
    conferir_host(&r.url)?;
    if r.status != 200 {
        return Err(Erro::valor(format!("o serviço respondeu {}", r.status)));
    }
    Ok(r.corpo)
}

/// Variação dentro do que o IPCA já teve: um número fora disso é resposta errada.
fn plausivel(v: Decimal) -> bool {
    v > Decimal::from(-10) && v < Decimal::from(10)
}

/// SIDRA: `[{cabeçalho}, {"D3C": "202611", "V": "0.36", ...}, ...]`.
pub fn ler_sidra(corpo: &[u8]) -> Res<BTreeMap<String, Decimal>> {
    let v: Value = serde_json::from_slice(corpo).map_err(|_| Erro::valor("resposta do IBGE ilegível"))?;
    let mut out = BTreeMap::new();
    for linha in v.as_array().into_iter().flatten().skip(1) {
        let (Some(per), Some(valor)) = (linha["D3C"].as_str(), linha["V"].as_str()) else { continue };
        if per.len() != 6 || !per.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Some(x) = decimal(valor).filter(|x| plausivel(*x)) else { continue };
        if let Some(mes) = mes_de(&format!("{}-{}", &per[..4], &per[4..])) {
            out.insert(mes, x);
        }
    }
    Ok(out)
}

/// SGS: `[{"data": "01/11/2026", "valor": "0.36"}, ...]`.
pub fn ler_sgs(corpo: &[u8]) -> Res<BTreeMap<String, Decimal>> {
    let v: Value = serde_json::from_slice(corpo).map_err(|_| Erro::valor("resposta do Banco Central ilegível"))?;
    let mut out = BTreeMap::new();
    for linha in v.as_array().into_iter().flatten() {
        let (Some(data), Some(valor)) = (linha["data"].as_str(), linha["valor"].as_str()) else { continue };
        let Some(x) = decimal(valor).filter(|x| plausivel(*x)) else { continue };
        let partes: Vec<&str> = data.split('/').collect();
        if let [_, m, a] = partes[..]
            && let Some(mes) = mes_de(&format!("{a}-{m}"))
        {
            out.insert(mes, x);
        }
    }
    Ok(out)
}

/// A série completa (desde 12/2024) tem de vir: uma resposta curta não apaga nada.
fn conferir_serie(serie: &BTreeMap<String, Decimal>) -> Res<()> {
    let completa = ["2024-12", "2025-01", "2025-06", "2025-12"].iter().all(|m| serie.contains_key(*m));
    if serie.len() < 12 || !completa {
        return Err(Erro::valor("a série do IPCA veio incompleta"));
    }
    Ok(())
}

fn buscar_ipca() -> Res<(BTreeMap<String, Decimal>, &'static str)> {
    let fim = mes_atual().replace('-', "");
    let ibge = format!("https://apisidra.ibge.gov.br/values/t/1737/n1/all/v/63/p/202412-{fim}");
    let erro_ibge = match baixar(&ibge).and_then(|c| ler_sidra(&c)).and_then(|s| conferir_serie(&s).map(|_| s)) {
        Ok(s) => return Ok((s, FONTE_IBGE)),
        Err(e) => e,
    };
    registro::aviso("redutor", &format!("IPCA: o IBGE não respondeu ({erro_ibge}); tentando o Banco Central."));
    let bcb = "https://api.bcb.gov.br/dados/serie/bcdata.sgs.433/dados?formato=json&dataInicial=01/12/2024";
    match baixar(bcb).and_then(|c| ler_sgs(&c)).and_then(|s| conferir_serie(&s).map(|_| s)) {
        Ok(s) => Ok((s, FONTE_BCB)),
        Err(e) => Err(Erro::valor(format!(
            "Não foi possível consultar o IPCA (IBGE: {erro_ibge}; Banco Central: {e})."
        ))),
    }
}

/// Guarda o valor provisório dos meses que já estão valendo sem o IPCA (art. 3º, § 1º): ele não
/// muda quando o IBGE publicar, só o reajuste seguinte compensa.
fn fixar_provisorios(e: &mut Estado) -> bool {
    let atual = mes_atual();
    let mut mudou = false;
    for m in calcular(e, &atual) {
        if m.provisorio && m.oficial.is_none() && !e.provisorios.contains_key(&m.mes) {
            e.provisorios.insert(m.mes.clone(), (m.calculado, m.ipca.unwrap_or_default()));
            registro::aviso(
                "redutor",
                &format!(
                    "Redutor social de {}: o IPCA de {} não saiu a tempo; vale o provisório R$ {} (média de 12 meses, {}%).",
                    m.mes, m.ipca_mes, texto_valor(m.calculado), centavos(m.ipca.unwrap_or_default()).normalize()
                ),
            );
            mudou = true;
        }
    }
    mudou
}

/// A emissão usou um valor provisório: ele fica valendo no mês inteiro (art. 3º, § 1º), mesmo
/// que o IBGE publique depois.
fn fixar_provisorio_do_mes(mes: &str) {
    let _trava = TRAVA.lock().unwrap_or_else(PoisonError::into_inner);
    let mut e = ler();
    if e.provisorios.contains_key(mes) {
        return;
    }
    if fixar_provisorios(&mut e)
        && let Err(g) = gravar(&e)
    {
        registro::aviso("redutor", &format!("Não foi possível gravar {ARQUIVO}: {g}"));
    }
}

/// Consulta o IPCA e grava. `origem` vai para o log ("botão", "automática", "emissão").
fn atualizar(origem: &str) -> Res<Estado> {
    let _trava = TRAVA.lock().unwrap_or_else(PoisonError::into_inner);
    let mut e = ler();
    registro::info("redutor", &format!("IPCA: consultando ({origem})."));
    e.tentativa_em = agora();
    match buscar_ipca() {
        Ok((serie, fonte)) => {
            let antes = e.ipca.keys().next_back().cloned().unwrap_or_default();
            e.ipca.extend(serie);
            e.fonte = fonte.to_owned();
            e.consultado_em = e.tentativa_em.clone();
            e.ultimo_erro.clear();
            let depois = e.ipca.keys().next_back().cloned().unwrap_or_default();
            fixar_provisorios(&mut e);
            gravar(&e)?;
            registro::info(
                "redutor",
                &format!(
                    "IPCA atualizado pelo {fonte}: último mês {depois}{}.",
                    if depois != antes { " (novo)" } else { ", sem novidade" }
                ),
            );
            Ok(e)
        }
        Err(erro) => {
            e.ultimo_erro = erro.to_string();
            fixar_provisorios(&mut e);
            if let Err(g) = gravar(&e) {
                registro::aviso("redutor", &format!("Não foi possível gravar {ARQUIVO}: {g}"));
            }
            registro::aviso("redutor", &format!("IPCA ({origem}): {erro}"));
            Err(erro)
        }
    }
}

/// Precisa consultar: nunca tentou ou a última tentativa tem mais de 12 h.
fn desatualizado(e: &Estado) -> bool {
    let tentou_ha = horas_desde(&e.tentativa_em);
    tentou_ha.is_none_or(|h| h >= INTERVALO_H)
}

/// Consulta em segundo plano quando a última tem mais de 12 h (uma de cada vez).
pub fn atualizar_em_segundo_plano_se_preciso() {
    if !desatualizado(&ler()) || EM_SEGUNDO_PLANO.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::thread::Builder::new().name("redutor-ipca".into()).spawn(|| {
        let _ = atualizar("automática");
        EM_SEGUNDO_PLANO.store(false, Ordering::SeqCst);
    });
}

// ------------------------------------------------------------------------------------------- //
// Métodos da tela
// ------------------------------------------------------------------------------------------- //
fn situacao_de(e: &Estado) -> Value {
    let ultimo = ultimo_mes(e);
    let meses = calcular(e, &ultimo);
    let atual = mes_atual();
    json!({
        "meses": meses.iter().rev().take(HISTORICO).map(mes_json).collect::<Vec<_>>(),
        "atual": meses.iter().find(|m| m.mes == atual).map(mes_json),
        "fonte": e.fonte,
        "consultado_em": e.consultado_em,
        "ultimo_ipca": e.ipca.keys().next_back(),
        "ultimo_erro": e.ultimo_erro,
        "em_andamento": EM_SEGUNDO_PLANO.load(Ordering::SeqCst),
    })
}

/// A tabela dos últimos meses (e dispara a consulta automática, se for a hora).
pub fn situacao() -> Res<Value> {
    atualizar_em_segundo_plano_se_preciso();
    Ok(situacao_de(&ler()))
}

/// Botão "Atualizar".
pub fn atualizar_agora() -> Res<Value> {
    let e = atualizar("botão")?;
    Ok(situacao_de(&e))
}

/// O valor publicado pela RFB/CGIBS para o mês (vazio: volta ao calculado).
pub fn definir_oficial(mes: &str, valor: &str) -> Res<Value> {
    let mes = mes_de(mes).ok_or_else(|| Erro::valor("Informe o mês (AAAA-MM)."))?;
    if mes.as_str() < PRIMEIRO_MES {
        return Err(Erro::valor("O redutor social começou em janeiro de 2025."));
    }
    let _trava = TRAVA.lock().unwrap_or_else(PoisonError::into_inner);
    let mut e = ler();
    if valor.trim().is_empty() {
        e.oficiais.remove(&mes);
        registro::info("redutor", &format!("Redutor social de {mes}: valor oficial retirado; vale o calculado."));
    } else {
        let v = decimal(valor)
            .filter(|v| *v > Decimal::ZERO && *v < Decimal::from(100_000))
            .ok_or_else(|| Erro::valor("Valor oficial inválido."))?;
        e.oficiais.insert(mes.clone(), centavos(v));
        registro::info("redutor", &format!("Redutor social de {mes}: valor oficial R$ {} informado.", texto_valor(v)));
    }
    gravar(&e)?;
    Ok(situacao_de(&e))
}

// ------------------------------------------------------------------------------------------- //
// O que já foi usado no mês, por imóvel
// ------------------------------------------------------------------------------------------- //
/// Como o imóvel é reconhecido de uma nota para outra: pelo CIB, pela inscrição imobiliária ou
/// pelo endereço (CEP, número e complemento).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Imovel {
    pub cib: String,
    pub inscricao: String,
    pub cep: String,
    pub numero: String,
    pub complemento: String,
}

fn so_alfanum(v: &str) -> String {
    v.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect()
}

impl Imovel {
    pub fn novo(cib: &str, inscricao: &str, cep: &str, numero: &str, complemento: &str) -> Imovel {
        Imovel {
            cib: so_alfanum(&crate::texto::cib_normalizado(cib.trim())),
            inscricao: so_alfanum(inscricao),
            cep: cep.chars().filter(char::is_ascii_digit).collect(),
            numero: so_alfanum(numero),
            complemento: so_alfanum(complemento),
        }
    }

    fn mesmo(&self, o: &Imovel) -> bool {
        (!self.cib.is_empty() && self.cib == o.cib)
            || (!self.inscricao.is_empty() && self.inscricao == o.inscricao)
            || (!self.cep.is_empty()
                && self.cep == o.cep
                && self.numero == o.numero
                && self.complemento == o.complemento)
    }
}

/// O redutor de uma nota (emitida ou na fila), por imóvel.
#[derive(Debug, Clone, Default)]
pub struct UsoNaNota {
    pub ambiente: String,
    /// AAAA-MM do vencimento original (ou da competência, sem vencimento).
    pub mes: String,
    pub copropriedade: Decimal,
    pub imoveis: Vec<(Imovel, Decimal)>,
}

const MARCA_REDUTOR: &[u8] = b"tpAjusteBCLocImoveis>04<";

/// Filtro rápido, antes de abrir o XML: só interessa o que tem uma parcela 04.
pub fn tem_redutor(xml: &[u8]) -> bool {
    xml.windows(MARCA_REDUTOR.len()).any(|w| w == MARCA_REDUTOR)
}

/// Lê o redutor (parcelas 04) de uma DPS ou NFS-e. Nulo: a nota não tem redutor.
pub fn uso_no_xml(xml: &[u8]) -> Option<UsoNaNota> {
    if !tem_redutor(xml) {
        return None;
    }
    let texto = std::str::from_utf8(xml).ok()?;
    let doc = roxmltree::Document::parse(texto.strip_prefix('\u{feff}').unwrap_or(texto)).ok()?;
    let inf = doc.descendants().find(|n| n.has_tag_name("infDPS"))?;
    let filho = |n: roxmltree::Node, nome: &str| -> String {
        n.children().find(|c| c.has_tag_name(nome)).and_then(|c| c.text()).unwrap_or("").trim().to_owned()
    };
    let desc = |n: roxmltree::Node, nome: &str| -> String {
        n.descendants().find(|c| c.has_tag_name(nome)).and_then(|c| c.text()).unwrap_or("").trim().to_owned()
    };
    let imovel = inf.descendants().find(|n| n.has_tag_name("imovel"))?;
    let locacao = imovel.children().find(|n| n.has_tag_name("gLocacao"));
    let venc = locacao.map(|l| filho(l, "dVencOrig")).unwrap_or_default();
    let mes = mes_de(&venc).or_else(|| mes_de(&filho(inf, "dCompet")))?;
    let copropriedade = locacao
        .and_then(|l| decimal(&filho(l, "pCopropriedade")))
        .unwrap_or(Decimal::ONE_HUNDRED);
    let mut imoveis = Vec::new();
    for u in imovel.children().filter(|n| n.has_tag_name("gUnidImob")) {
        let redutor: Decimal = u
            .children()
            .filter(|a| a.has_tag_name("gAjusteBCLocImoveis") && filho(*a, "tpAjusteBCLocImoveis") == "04")
            .filter_map(|a| decimal(&filho(a, "vAjusteBCLocImoveis")))
            .sum();
        if redutor > Decimal::ZERO {
            let end = u.children().find(|n| n.has_tag_name("end"));
            let de_end = |nome: &str| end.map(|e| desc(e, nome)).unwrap_or_default();
            let id = Imovel::novo(
                &filho(u, "cCIB"),
                &filho(u, "inscImobFisc"),
                &de_end("CEP"),
                &de_end("nro"),
                &de_end("xCpl"),
            );
            imoveis.push((id, redutor));
        }
    }
    Some(UsoNaNota { ambiente: filho(inf, "tpAmb"), mes, copropriedade, imoveis })
}

/// O que as notas válidas do prestador já usaram do redutor de um imóvel num mês de aluguel, em
/// "parte" (valor × %), e quantas notas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Usado {
    pub parte: Decimal,
    pub notas: usize,
}

/// Todas as notas com redutor do prestador no ambiente que podem ser do mês: as do Cofre
/// (sem cancelamento nem substituição, menos a que está sendo substituída) e as que esperam na
/// fila de transmissão.
fn notas_com_redutor(prestador: &str, ambiente: &str, mes: &str, substituida: &str) -> Res<Vec<UsoNaNota>> {
    let desde = format!("{}-01", somar_meses(mes, -(MESES_ANTES as i32)));
    let mut out: Vec<UsoNaNota> = Vec::new();
    for xml in crate::cofre::emitidas_validas_desde(prestador, ambiente, &desde, substituida, tem_redutor)? {
        out.extend(uso_no_xml(&xml));
    }
    for xml in crate::emissao::dps_na_fila(prestador)? {
        out.extend(uso_no_xml(&xml).filter(|u| u.ambiente == ambiente));
    }
    Ok(out)
}

fn usado_em(notas: &[UsoNaNota], imovel: &Imovel, mes: &str) -> Usado {
    let mut u = Usado::default();
    for n in notas.iter().filter(|n| n.mes == mes) {
        let parte: Decimal = n
            .imoveis
            .iter()
            .filter(|(i, _)| i.mesmo(imovel))
            .map(|(_, v)| *v * n.copropriedade / Decimal::ONE_HUNDRED)
            .sum();
        if parte > Decimal::ZERO {
            u.parte += parte;
            u.notas += 1;
        }
    }
    u
}

/// O que ainda cabe do redutor (valor inteiro do imóvel, como vai na nota) para quem tem
/// `copropriedade`%: (valor do mês × % − parte já usada) / %.
fn disponivel_inteiro(valor_mes: Decimal, usado: &Usado, copropriedade: Decimal) -> Decimal {
    if copropriedade <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    let parte_mes = valor_mes * copropriedade / Decimal::ONE_HUNDRED;
    let resto = (parte_mes - usado.parte).max(Decimal::ZERO);
    (resto * Decimal::ONE_HUNDRED / copropriedade)
        .round_dp_with_strategy(2, RoundingStrategy::ToZero)
}

/// O redutor do mês de competência; sem o IPCA dele, tenta consultar antes (a emissão já
/// depende da rede).
fn valor_para_emissao(competencia: &str) -> Res<Mes> {
    let mes = mes_de(competencia).ok_or_else(|| Erro::valor("Redutor social: informe a competência da nota."))?;
    let mut e = ler();
    let precisa = do_mes(&e, &mes).is_some_and(|m| m.provisorio && m.oficial.is_none() && !e.provisorios.contains_key(&mes));
    if precisa && minutos_desde(&e.tentativa_em).is_none_or(|m| m >= INTERVALO_EMISSAO_MIN) {
        match atualizar("emissão") {
            Ok(novo) => e = novo,
            Err(_) => e = ler(),
        }
    } else {
        atualizar_em_segundo_plano_se_preciso();
    }
    do_mes(&e, &mes).ok_or_else(|| Erro::valor("O redutor social começou em janeiro de 2025."))
}

/// Para a tela (Emitir): o redutor do mês e o que ainda cabe em cada imóvel.
/// Argumentos: prestador, ambiente, competencia (AAAA-MM-DD), vencimento (AAAA-MM-DD, opcional),
/// copropriedade (%), substituida (chave, opcional), imoveis [{cCIB, inscImobFisc, CEP, nro, xCpl}].
pub fn disponivel(a: &Value) -> Res<Value> {
    let texto = |c: &str| a[c].as_str().unwrap_or("").trim().to_owned();
    let prestador = texto("prestador");
    let ambiente = if texto("ambiente") == "1" { "1" } else { "2" };
    let competencia = texto("competencia");
    let mes_venc = mes_de(&texto("vencimento"))
        .or_else(|| mes_de(&competencia))
        .ok_or_else(|| Erro::valor("Redutor social: informe a competência da nota."))?;
    let copropriedade = decimal(&texto("copropriedade")).unwrap_or(Decimal::ONE_HUNDRED);
    let m = valor_para_emissao(&competencia)?;
    let notas = notas_com_redutor(&prestador, ambiente, &mes_venc, &texto("substituida"))?;
    let imoveis: Vec<Value> = a["imoveis"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|u| {
            let t = |c: &str| u[c].as_str().unwrap_or("");
            let id = Imovel::novo(t("cCIB"), t("inscImobFisc"), t("CEP"), t("nro"), t("xCpl"));
            let usado = usado_em(&notas, &id, &mes_venc);
            json!({
                "usado": texto_valor(usado.parte),
                "notas": usado.notas,
                "disponivel": texto_valor(disponivel_inteiro(m.valor, &usado, copropriedade)),
            })
        })
        .collect();
    Ok(json!({
        "mes": m.mes,
        "mes_aluguel": mes_venc,
        "valor_mes": texto_valor(m.valor),
        "provisorio": m.provisorio && m.oficial.is_none(),
        "imoveis": imoveis,
    }))
}

// ------------------------------------------------------------------------------------------- //
// Na emissão
// ------------------------------------------------------------------------------------------- //
/// Uma parcela 04 da config final: a seção e o valor (vazio = automático).
struct Parcela {
    secao: String,
    unidade: String,
    valor: Option<Decimal>,
}

fn imovel_da_config(cfg: &Ini, unidade: &str) -> Imovel {
    let end = format!("{unidade}.end");
    Imovel::novo(
        &cfg.val(unidade, "cCIB", ""),
        &cfg.val(unidade, "inscImobFisc", ""),
        &cfg.val(&end, "CEP", ""),
        &cfg.val(&end, "nro", ""),
        &cfg.val(&end, "xCpl", ""),
    )
}

fn numero_da_unidade(unidade: &str) -> &str {
    unidade.rsplit('.').next().unwrap_or("?")
}

/// Preenche o redutor social automático (parcela 04 sem valor) com o que ainda cabe no mês para
/// cada imóvel, até o limite da base; sem saldo, a parcela sai da nota. Um valor digitado fica
/// como está, com aviso no log se passar do que cabe. Só a config final da locação.
pub fn aplicar(cfg: &mut Ini, prestador: &str, ambiente: &str) -> Res<()> {
    if !leiaute::e_imovel(&cfg.val("serv.cServ", "cTribNac", "")) {
        return Ok(());
    }
    let mut parcelas: Vec<Parcela> = Vec::new();
    let mut outras = Decimal::ZERO;
    for s in cfg.secoes() {
        let Some((unidade, _)) = s.split_once(".gAjusteBCLocImoveis.") else { continue };
        if !s.starts_with("IBSCBS.imovel.gUnidImob.") {
            continue;
        }
        let valor = cfg.val(s, "vAjusteBCLocImoveis", "");
        let valor = if valor.trim().is_empty() {
            None
        } else {
            Some(decimal(&valor).ok_or_else(|| Erro::valor("Valor do ajuste da locação inválido."))?)
        };
        if cfg.val(s, "tpAjusteBCLocImoveis", "") == "04" {
            parcelas.push(Parcela { secao: s.to_owned(), unidade: unidade.to_owned(), valor });
        } else {
            outras += valor.unwrap_or_default();
        }
    }
    if parcelas.is_empty() {
        return Ok(());
    }
    let secao = "IBSCBS.imovel.gLocacao";
    let p_texto = cfg.val(secao, "pCopropriedade", "100.00");
    let copropriedade = decimal(&p_texto).unwrap_or(Decimal::ONE_HUNDRED);
    let total = decimal(&leiaute::total_da_operacao(&cfg.val("valores.vServPrest", "vServ", ""), &p_texto)?)
        .unwrap_or_default();
    let desconto = cfg.val("valores.vDescCondIncond", "vDescIncond", "");
    let desconto = if desconto.trim().is_empty() {
        Decimal::ZERO
    } else {
        decimal(&leiaute::total_da_operacao(&desconto, &p_texto)?).unwrap_or_default()
    };
    let competencia = cfg.val("dps", "dCompet", "");
    let mes_venc = mes_de(&cfg.val(secao, "dVencOrig", ""))
        .or_else(|| mes_de(&competencia))
        .ok_or_else(|| Erro::valor("Redutor social: informe a competência da nota."))?;
    let m = valor_para_emissao(&competencia)?;
    if m.provisorio && m.oficial.is_none() {
        fixar_provisorio_do_mes(&m.mes);
    }
    let substituida = crate::texto::only_digits(&cfg.val("subst", "chSubstda", ""));
    let notas = notas_com_redutor(prestador, ambiente, &mes_venc, &substituida)?;
    // A base que sobra para o redutor: o total menos o desconto incondicionado e as outras
    // parcelas (e os redutores digitados, que valem como estão).
    let digitados: Decimal = parcelas.iter().filter_map(|p| p.valor).sum();
    let mut base = (total - desconto - outras - digitados).max(Decimal::ZERO);
    // Na mesma nota, o mesmo imóvel em duas unidades não ganha dois redutores.
    let mut nesta: Vec<(Imovel, Decimal)> = Vec::new();
    for p in &parcelas {
        let imovel = imovel_da_config(cfg, &p.unidade);
        let mut usado = usado_em(&notas, &imovel, &mes_venc);
        for (_, v) in nesta.iter().filter(|(i, _)| i.mesmo(&imovel)) {
            usado.parte += *v * copropriedade / Decimal::ONE_HUNDRED;
        }
        let cabe = disponivel_inteiro(m.valor, &usado, copropriedade);
        let n = numero_da_unidade(&p.unidade);
        let valor = match p.valor {
            Some(v) => {
                if v > cabe {
                    registro::aviso(
                        "redutor",
                        &format!(
                            "Unidade {n}: redutor social digitado R$ {} acima do que cabe no mês {mes_venc} (R$ {}; já usado R$ {} em {} nota(s)).",
                            texto_valor(v), texto_valor(cabe), texto_valor(usado.parte), usado.notas
                        ),
                    );
                }
                v
            }
            None => {
                let v = cabe.min(base).max(Decimal::ZERO);
                base -= v;
                if v > Decimal::ZERO {
                    cfg.por(&p.secao, "vAjusteBCLocImoveis", &texto_valor(v));
                } else {
                    cfg.remover_secao(&p.secao);
                }
                registro::info(
                    "redutor",
                    &format!(
                        "Unidade {n}: redutor social automático R$ {} (mês do aluguel {mes_venc}, valor de {} R$ {}{}, já usado R$ {} em {} nota(s)).",
                        texto_valor(v), m.mes, texto_valor(m.valor),
                        if m.provisorio && m.oficial.is_none() { " provisório" } else { "" },
                        texto_valor(usado.parte), usado.notas
                    ),
                );
                v
            }
        };
        nesta.push((imovel, valor));
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------- //
// Testes
// ------------------------------------------------------------------------------------------- //
#[cfg(test)]
mod testes {
    use super::*;

    fn d(v: &str) -> Decimal {
        decimal(v).unwrap()
    }

    #[test]
    fn meses() {
        assert_eq!(somar_meses("2026-12", 1), "2027-01");
        assert_eq!(somar_meses("2027-01", -2), "2026-11");
        assert_eq!(mes_de("2026-12-18"), Some("2026-12".into()));
        assert_eq!(mes_de("2026-13-01"), None);
    }

    #[test]
    fn cadeia_do_ipca() {
        let e = Estado::embutido();
        let meses = calcular(&e, "2027-01");
        let de = |m: &str| meses.iter().find(|x| x.mes == m).unwrap().clone();
        assert_eq!(de("2025-01").valor, d("600.00"));
        assert_eq!(de("2025-02").valor, d("600.00"));
        // Março de 2025: IPCA de janeiro (0,16%) por 16 de 31 dias.
        let marco = de("2025-03");
        assert!(marco.proporcional);
        assert_eq!(marco.valor, d("600.50"));
        // Abril: fevereiro inteiro (1,31%).
        assert_eq!(de("2025-04").valor, centavos(d("600.50") * d("1.0131")));
        let dez = de("2026-12").valor;
        assert!(dez > d("650") && dez < d("651.5"), "{dez}");
        let jan = de("2027-01");
        assert!(!jan.provisorio);
        assert_eq!(jan.ipca_mes, "2026-11");
        assert_eq!(jan.valor, centavos(dez * d("1.0036")));
    }

    #[test]
    fn provisorio_e_oficial() {
        let mut e = Estado::embutido();
        // Sem o IPCA de 12/2026, fevereiro de 2027 sai pela média de 12 meses.
        let fev = do_mes(&e, "2027-02").unwrap();
        assert!(fev.provisorio);
        let media = media_12(&e.ipca, "2026-11").unwrap();
        assert_eq!(fev.ipca, Some(media));
        // O valor oficial prevalece e vira a base do mês seguinte.
        e.oficiais.insert("2027-01".into(), d("653.05"));
        let jan = do_mes(&e, "2027-01").unwrap();
        assert_eq!(jan.valor, d("653.05"));
        let fev = do_mes(&e, "2027-02").unwrap();
        assert_eq!(fev.calculado, centavos(d("653.05") * (Decimal::ONE + media / Decimal::ONE_HUNDRED)));
        // O provisório que valeu no mês não muda quando o IBGE publica; o mês seguinte usa o real.
        e.provisorios.insert("2027-02".into(), (fev.calculado, media));
        e.ipca.insert("2026-12".into(), d("0.50"));
        let fev2 = do_mes(&e, "2027-02").unwrap();
        assert_eq!(fev2.valor, fev.calculado);
        assert_eq!(fev2.calculado, centavos(d("653.05") * d("1.005")));
        let mar = do_mes(&e, "2027-03").unwrap();
        assert!(mar.provisorio);
        assert_eq!(mar.mes, "2027-03");
    }

    #[test]
    fn respostas_das_fontes() {
        let sidra = br#"[{"D3C":"Mes (Codigo)","V":"Valor"},{"D3C":"202611","V":"0.36"},{"D3C":"202612","V":"..."}]"#;
        let s = ler_sidra(sidra).unwrap();
        assert_eq!(s.get("2026-11"), Some(&d("0.36")));
        assert_eq!(s.len(), 1);
        let sgs = br#"[{"data":"01/11/2026","valor":"0.36"},{"data":"01/10/2026","valor":"99"}]"#;
        let s = ler_sgs(sgs).unwrap();
        assert_eq!(s.len(), 1);
        assert!(conferir_serie(&s).is_err());
        assert!(conferir_host("https://apisidra.ibge.gov.br/values/t/1737").is_ok());
        assert!(conferir_host("http://apisidra.ibge.gov.br/values").is_err());
        assert!(conferir_host("https://apisidra.ibge.gov.br.exemplo.com/x").is_err());
    }

    fn dps(venc: &str, p: &str, unidades: &str) -> Vec<u8> {
        format!(
            "<DPS xmlns=\"http://www.sped.fazenda.gov.br/nfse\"><infDPS><tpAmb>2</tpAmb><dCompet>2026-12-10</dCompet>\
             <IBSCBS><imovel><gLocacao><pCopropriedade>{p}</pCopropriedade><dVencOrig>{venc}</dVencOrig></gLocacao>{unidades}</imovel></IBSCBS></infDPS></DPS>"
        )
        .into_bytes()
    }

    fn unidade(cib: &str, cep: &str, nro: &str, redutor: &str) -> String {
        let id = if cib.is_empty() {
            format!("<end><endNac><CEP>{cep}</CEP></endNac><xLgr>Rua A</xLgr><nro>{nro}</nro></end>")
        } else {
            format!("<cCIB>{cib}</cCIB>")
        };
        format!(
            "<gUnidImob>{id}<gAjusteBCLocImoveis><tpAjusteBCLocImoveis>04</tpAjusteBCLocImoveis>\
             <vAjusteBCLocImoveis>{redutor}</vAjusteBCLocImoveis></gAjusteBCLocImoveis></gUnidImob>"
        )
    }

    #[test]
    fn uso_por_imovel_e_mes() {
        let a = uso_no_xml(&dps("2026-12-05", "100.00", &unidade("", "01001000", "10", "400.00"))).unwrap();
        let b = uso_no_xml(&dps("2026-12-05", "100.00", &unidade("", "01001000", "12", "650.71"))).unwrap();
        let c = uso_no_xml(&dps("2026-11-05", "100.00", &unidade("", "01001000", "10", "650.71"))).unwrap();
        assert_eq!(a.ambiente, "2");
        assert_eq!(a.mes, "2026-12");
        let notas = vec![a, b, c];
        let imovel = Imovel::novo("", "", "01001-000", "10", "");
        let usado = usado_em(&notas, &imovel, "2026-12");
        // Só a nota do mesmo imóvel e do mesmo mês de aluguel conta.
        assert_eq!(usado, Usado { parte: d("400.00"), notas: 1 });
        assert_eq!(disponivel_inteiro(d("650.71"), &usado, d("100")), d("250.71"));
        // Sem redutor: nada a ler.
        assert!(uso_no_xml(b"<DPS><infDPS><tpAmb>2</tpAmb></infDPS></DPS>").is_none());
    }

    #[test]
    fn copropriedade_em_parte() {
        // 50%: a nota informa o redutor inteiro (600) e usa a parte (300).
        let n = uso_no_xml(&dps("2026-12-05", "50.00", &unidade("", "01001000", "10", "300.00"))).unwrap();
        let imovel = Imovel::novo("", "", "01001000", "10", "");
        let usado = usado_em(&[n], &imovel, "2026-12");
        assert_eq!(usado.parte, d("150.00"));
        // Valor do mês 600 a 50% = 300 de parte; já usou 150: cabem 150 de parte = 300 inteiros.
        assert_eq!(disponivel_inteiro(d("600.00"), &usado, d("50")), d("300.00"));
        assert_eq!(disponivel_inteiro(d("600.00"), &Usado::default(), d("0")), Decimal::ZERO);
    }
}
