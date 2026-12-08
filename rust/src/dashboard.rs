//! Agregados das NFS-e emitidas, em centavos. A receita segue os valores fiscais do Cofre.

use std::collections::{BTreeMap, HashMap};

use chrono::{Datelike, Days, Months, NaiveDate};
use rusqlite::params;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::Serialize;
use serde_json::{Value, json};

use crate::cofre;
use crate::erro::{Erro, Res};

#[derive(Default, Serialize)]
struct Valores {
    bruto: i64,
    liquido: i64,
    notas: u64,
}

impl Valores {
    fn somar(&mut self, bruto: i64, liquido: i64) {
        self.bruto += bruto;
        self.liquido += liquido;
        self.notas += 1;
    }
}

#[derive(Serialize)]
struct Faixa {
    #[serde(serialize_with = "serializar_data")]
    inicio: NaiveDate,
    #[serde(serialize_with = "serializar_data")]
    fim: NaiveDate,
    #[serde(flatten)]
    valores: Valores,
}

fn serializar_data<S: serde::Serializer>(data: &NaiveDate, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(data)
}

#[derive(Serialize)]
struct Cliente {
    doc: String,
    nome: String,
    #[serde(flatten)]
    valores: Valores,
}

fn data(texto: &str) -> Res<NaiveDate> {
    NaiveDate::parse_from_str(texto, "%Y-%m-%d")
        .map_err(|_| Erro::valor("Informe datas válidas para o período do dashboard."))
}

fn criar_faixas(inicio: NaiveDate, fim: NaiveDate, dias: u64) -> Res<(&'static str, Vec<Faixa>)> {
    let grupo = match dias {
        1..=35 => "dia",
        36..=112 => "semana",
        113..=1830 => "mes",
        _ => "ano",
    };
    let mut faixas = Vec::new();
    let mut inicio = inicio;
    while inicio <= fim {
        let proxima = match grupo {
            "dia" => inicio.succ_opt(),
            "semana" => inicio.checked_add_days(Days::new(7)),
            "mes" => inicio
                .with_day(1)
                .and_then(|d| d.checked_add_months(Months::new(1))),
            _ => NaiveDate::from_ymd_opt(inicio.year() + 1, 1, 1),
        };
        let fim_da_faixa = proxima.and_then(|d| d.pred_opt()).unwrap_or(fim).min(fim);
        faixas.push(Faixa {
            inicio,
            fim: fim_da_faixa,
            valores: Valores::default(),
        });
        if faixas.len() > 100 {
            return Err(Erro::valor(
                "Selecione um período de até 100 anos para o dashboard.",
            ));
        }
        let Some(proxima) = proxima else { break };
        inicio = proxima;
    }
    Ok((grupo, faixas))
}

/// Quantas notas com XML ilegível o resumo aponta de uma vez (a busca vai uma a uma na SEFIN).
const XML_ILEGIVEIS_MAX: usize = 200;

fn ler_retencoes(xml: &[u8]) -> Option<i64> {
    let doc = roxmltree::Document::parse(std::str::from_utf8(xml).ok()?).ok()?;
    let inf = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("infNFSe"))?;
    let valores = inf.children().find(|n| n.has_tag_name("valores"))?;
    // vTotalRet é opcional. Ausente em um XML íntegro significa que não foi informado.
    let Some(campo) = valores.children().find(|n| n.has_tag_name("vTotalRet")) else {
        return Some(0);
    };
    let valor = campo.text()?.trim().parse::<Decimal>().ok()?;
    valor.checked_mul(Decimal::from(100))?.round().to_i64()
}

pub(crate) fn resumo(
    dono: &str,
    ini: &str,
    fim: &str,
    competencia: bool,
    movimento: bool,
    anteriores: &[[String; 2]],
) -> Res<Value> {
    let (inicio, fim) = (data(ini)?, data(fim)?);
    if fim < inicio {
        return Err(Erro::valor(
            "A data final precisa ser igual ou posterior à inicial.",
        ));
    }
    let dias = (fim - inicio).num_days() as u64 + 1;
    let anterior_ini = inicio
        .checked_sub_days(Days::new(dias))
        .ok_or_else(|| Erro::valor("O período anterior está fora do calendário suportado."))?;
    let anterior_fim = inicio - Days::new(1);
    let (grupo, mut faixas) = criar_faixas(inicio, fim, dias)?;
    if anteriores.len() > 3 {
        return Err(Erro::valor("Selecione até três períodos anteriores."));
    }
    let mut periodos = Vec::new();
    for [de, ate] in anteriores {
        let (de, ate) = (data(de)?, data(ate)?);
        if ate < de || de >= inicio || ate >= fim || (ate - de).num_days() > 36_600 {
            return Err(Erro::valor("Informe um período anterior válido."));
        }
        periodos.push((de.to_string(), ate.to_string()));
    }
    let passo = if dias == 1 && (!competencia || movimento) {
        "hora"
    } else if dias > 1830 {
        "mes"
    } else {
        "dia"
    };
    let mut pontos = BTreeMap::<String, Valores>::new();
    let mut historico = vec![Vec::<(String, i64, i64, i64)>::new(); periodos.len()];
    let mut total = Valores::default();
    let mut anterior = Valores::default();
    let mut retencoes = 0;
    let mut xml_indisponiveis = 0;
    // As notas cujo XML guardado não abre (ou sumiu): a tela oferece buscar de novo na SEFIN.
    let mut xml_ilegiveis: Vec<i64> = Vec::new();
    let mut clientes = HashMap::new();
    let dono = cofre::so_doc(dono);
    if dono.is_empty() {
        return Err(Erro::valor("Selecione um prestador."));
    }
    if cofre::existe() {
        // Uma leitura ordenada garante o mesmo conjunto de notas para os totais e os gráficos.
        let mut con = cofre::conn()?;
        let con = con.transaction()?;
        let coluna = cofre::coluna_de_data(competencia, movimento);
        let chave = match passo {
            "hora" if movimento => "COALESCE(strftime('%H', NULLIF(entrou, 0), 'unixepoch', 'localtime'), '')".to_string(),
            "hora" => "CASE WHEN substr(dhProc, 12, 2) GLOB '[0-2][0-9]'
                         AND substr(dhProc, 12, 2) < '24' THEN substr(dhProc, 12, 2)
                         ELSE '' END"
                .to_string(),
            "mes" => format!("substr({coluna}, 1, 7) || '-01'"),
            _ => coluna.to_string(),
        };
        let filtro = format!(
            "dono = ?1 AND emit_doc = ?1 AND amb = '1' AND papel = 'E'
             AND cancelada = 0 AND subst_por = '' AND {coluna} BETWEEN ?2 AND ?3"
        );
        let mut st = con.prepare(&format!(
            "SELECT id, {coluna}, toma_doc, toma_nome,
                    CAST(round(vServ * 100) AS INTEGER), CAST(round(vLiq * 100) AS INTEGER),
                    {chave}
             FROM nota WHERE {filtro}
             ORDER BY {coluna}, id"
        ))?;
        let desde = if periodos.is_empty() {
            anterior_ini
        } else {
            inicio
        };
        let mut linhas = st.query(params![dono, desde.to_string(), fim.to_string()])?;
        let mut faixa = 0;
        while let Some(nota) = linhas.next()? {
            let dia: String = nota.get(1)?;
            let Ok(dia) = data(&dia) else { continue };
            if dia > fim {
                continue;
            }
            let (bruto, liquido) = (nota.get(4)?, nota.get(5)?);
            if dia < inicio {
                anterior.somar(bruto, liquido);
                continue;
            }
            total.somar(bruto, liquido);
            pontos
                .entry(nota.get(6)?)
                .or_default()
                .somar(bruto, liquido);
            while dia > faixas[faixa].fim {
                faixa += 1;
            }
            faixas[faixa].valores.somar(bruto, liquido);
            let doc: String = nota.get(2)?;
            if !doc.is_empty() {
                let nome: String = nota.get(3)?;
                let c = clientes.entry(doc.clone()).or_insert_with(|| Cliente {
                    doc,
                    nome: String::new(),
                    valores: Valores::default(),
                });
                if !nome.trim().is_empty() {
                    c.nome = nome;
                }
                c.valores.somar(bruto, liquido);
            }
            let id: i64 = nota.get(0)?;
            let xml = match cofre::xml_disponivel_em(&con, id) {
                Ok(Some(xml)) => Some(xml),
                Ok(None) => None,
                Err(e) if cofre::e_xml_ilegivel(&e) => None,
                Err(_) => {
                    xml_indisponiveis += 1;
                    continue;
                }
            };
            if xml.is_none() && xml_ilegiveis.len() < XML_ILEGIVEIS_MAX {
                xml_ilegiveis.push(id);
            }
            match xml.and_then(|xml| ler_retencoes(&xml)) {
                Some(valor) => retencoes += valor,
                None => xml_indisponiveis += 1,
            }
        }
        if !periodos.is_empty() {
            let mut st = con.prepare(&format!(
                "SELECT {chave}, sum(CAST(round(vServ * 100) AS INTEGER)),
                        sum(CAST(round(vLiq * 100) AS INTEGER)), count(*)
                 FROM nota WHERE {filtro}
                 GROUP BY 1 ORDER BY 1"
            ))?;
            for ((de, ate), valores) in periodos.iter().zip(&mut historico) {
                *valores = st
                    .query_map(params![dono, de, ate], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                    })?
                    .collect::<Result<_, _>>()?;
            }
        }
    }
    let (anterior_ini, anterior_fim) = match periodos.first() {
        Some((de, ate)) => {
            for &(_, bruto, liquido, notas) in &historico[0] {
                anterior.bruto += bruto;
                anterior.liquido += liquido;
                anterior.notas += notas as u64;
            }
            (de.clone(), ate.clone())
        }
        None => (anterior_ini.to_string(), anterior_fim.to_string()),
    };
    let clientes = clientes.values().collect::<Vec<_>>();
    let ordenar = |liquido: bool| {
        let valor = |c: &Cliente| {
            if liquido {
                c.valores.liquido
            } else {
                c.valores.bruto
            }
        };
        let mut ranking = clientes.clone();
        ranking.sort_unstable_by(|a, b| valor(b).cmp(&valor(a)).then_with(|| a.doc.cmp(&b.doc)));
        ranking.truncate(5);
        ranking
    };
    Ok(json!({
        "total": total, "anterior": anterior, "grupo": grupo, "faixas": faixas,
        "anterior_ini": anterior_ini, "anterior_fim": anterior_fim,
        "retencoes": retencoes, "xml_indisponiveis": xml_indisponiveis, "xml_ilegiveis": xml_ilegiveis,
        "clientes": clientes.len(), "ranking_bruto": ordenar(false), "ranking_liquido": ordenar(true),
        "passo": passo,
        "series": std::iter::once(pontos.into_iter().map(|(chave, v)|
            (chave, v.bruto, v.liquido, v.notas as i64)).collect::<Vec<_>>())
            .chain(historico).collect::<Vec<_>>()
    }))
}

// ---- limite anual do MEI e do Simples Nacional (termômetro) ------------------------------- //

/// Limite anual de receita bruta do MEI no ano, em centavos, e a lei que o fixa. A LC 238/2026
/// sobe o limite para R$ 110 mil em 2027 e R$ 140 mil de 2028 em diante, sob a condição do
/// art. 3º (previsão na lei orçamentária).
fn limite_mei(ano: i32) -> (i64, &'static str, bool) {
    match ano {
        ..=2026 => (8_100_000, "LC 123/2006, art. 18-A, § 1º", false),
        2027 => (11_000_000, "LC 238/2026, art. 2º", true),
        _ => (14_000_000, "LC 238/2026, art. 1º", true),
    }
}

/// Limite da EPP e sublimite do ICMS e do ISS no Simples Nacional, em centavos.
const LIMITE_EPP: i64 = 480_000_000;
const SUBLIMITE_SIMPLES: i64 = 360_000_000;

/// Dias decorridos no ano a partir dos quais a projeção do ano faz sentido.
const DIAS_PARA_PROJECAO: u32 = 28;

/// Faixas de cor do termômetro, em percentual do limite: amarelo e laranja a partir destes
/// (vermelho ao bater o limite).
const AMARELO_PADRAO: u32 = 60;
const LARANJA_PADRAO: u32 = 80;
/// Teto dos valores digitados nos parâmetros (R$ 1 bilhão), em centavos.
const VALOR_MAXIMO: i64 = 100_000_000_000;

/// Parâmetros do termômetro, por prestador: `[geral]` com a data das notas e as faixas de cor;
/// `[<ano>]` com o limite e o sublimite próprios e a receita de fora do Cofre, em centavos.
fn arquivo_limite(dono: &str) -> String {
    format!("{}/config_limite.ini", crate::cadastro::prestador_dir(dono))
}

#[derive(Debug, Clone, PartialEq)]
struct ParametrosLimite {
    competencia: bool,
    amarelo: u32,
    laranja: u32,
    limite: Option<i64>,
    sublimite: Option<i64>,
    fora_do_cofre: i64,
}

fn ler_parametros(dono: &str, ano: i32) -> Res<ParametrosLimite> {
    let ini = crate::banco::load_ini(&arquivo_limite(dono), false)?;
    let secao = ano.to_string();
    let pct = |opcao: &str, padrao: u32| {
        ini.val("geral", opcao, "").trim().parse::<u32>().ok().filter(|v| (1..100).contains(v)).unwrap_or(padrao)
    };
    let (mut amarelo, mut laranja) = (pct("amarelo", AMARELO_PADRAO), pct("laranja", LARANJA_PADRAO));
    if amarelo >= laranja {
        (amarelo, laranja) = (AMARELO_PADRAO, LARANJA_PADRAO);
    }
    let valor = |opcao: &str| {
        ini.val(&secao, opcao, "").trim().parse::<i64>().ok().filter(|v| (1..=VALOR_MAXIMO).contains(v))
    };
    Ok(ParametrosLimite {
        competencia: ini.val("geral", "data", "competencia") != "emissao",
        amarelo,
        laranja,
        limite: valor("limite"),
        sublimite: valor("sublimite"),
        fora_do_cofre: valor("fora_do_cofre").unwrap_or(0),
    })
}

/// (limite, lei, condicionado à lei orçamentária?, sublimite) da lei para o regime no ano.
fn limite_da_lei(regime: &str, ano: i32) -> (i64, &'static str, bool, Option<i64>) {
    if regime == "2" {
        let (limite, fonte, condicional) = limite_mei(ano);
        (limite, fonte, condicional, None)
    } else {
        (LIMITE_EPP, "LC 123/2006, art. 3º, II, e art. 13-A", false, Some(SUBLIMITE_SIMPLES))
    }
}

/// O documento do prestador e o regime dele, desde que tenha limite anual (MEI ou ME/EPP).
fn regime_com_limite(dono: &str) -> Res<Option<(String, String)>> {
    let dono = cofre::so_doc(dono);
    if dono.is_empty() {
        return Err(Erro::valor("Selecione um prestador."));
    }
    let regime = crate::cadastro::get_prestador_form(&dono)?.opSimpNac;
    Ok((regime == "2" || regime == "3").then_some((dono, regime)))
}

/// Os parâmetros do termômetro no ano e os valores da lei, para a janela de parâmetros.
pub(crate) fn limite_parametros(dono: &str, ano: i32) -> Res<Value> {
    let Some((dono, regime)) = regime_com_limite(dono)? else {
        return Err(Erro::valor("O limite anual vale só para o MEI e a ME/EPP do Simples Nacional."));
    };
    let p = ler_parametros(&dono, ano)?;
    let (limite, fonte, condicional, sublimite) = limite_da_lei(&regime, ano);
    Ok(json!({
        "regime": regime, "ano": ano,
        "data": if p.competencia { "competencia" } else { "emissao" },
        "amarelo": p.amarelo, "laranja": p.laranja,
        "limite": p.limite, "sublimite": p.sublimite, "fora_do_cofre": p.fora_do_cofre,
        "lei": {
            "limite": limite, "sublimite": sublimite, "fonte": fonte,
            "condicional": condicional, "mensal": limite / 12,
        },
    }))
}

/// Grava os parâmetros do termômetro: os gerais (data das notas, faixas de cor) e os do ano
/// (limite e sublimite próprios, receita de fora do Cofre). Valores em centavos; nulo ou zero
/// no limite e no sublimite volta ao da lei.
pub(crate) fn salvar_limite_parametros(dono: &str, ano: i32, p: &Value) -> Res<Value> {
    let Some((dono, regime)) = regime_com_limite(dono)? else {
        return Err(Erro::valor("O limite anual vale só para o MEI e a ME/EPP do Simples Nacional."));
    };
    if !(2000..=2100).contains(&ano) {
        return Err(Erro::valor("Ano fora do calendário suportado."));
    }
    let data = p["data"].as_str().unwrap_or("competencia");
    if !matches!(data, "competencia" | "emissao") {
        return Err(Erro::valor("Escolha se as notas contam pela competência ou pela emissão."));
    }
    let pct = |campo: &str, padrao: u32| -> Res<u32> {
        match &p[campo] {
            Value::Null => Ok(padrao),
            v => match v.as_u64() {
                Some(x @ 1..=99) => Ok(x as u32),
                _ => Err(Erro::valor("As faixas de cor vão de 1% a 99%.")),
            },
        }
    };
    let (amarelo, laranja) = (pct("amarelo", AMARELO_PADRAO)?, pct("laranja", LARANJA_PADRAO)?);
    if amarelo >= laranja {
        return Err(Erro::valor("O amarelo precisa começar antes do laranja."));
    }
    let valor = |campo: &str| -> Res<Option<i64>> {
        match &p[campo] {
            Value::Null => Ok(None),
            v => match v.as_i64() {
                Some(0) => Ok(None),
                Some(x) if (1..=VALOR_MAXIMO).contains(&x) => Ok(Some(x)),
                _ => Err(Erro::valor("Digite um valor entre R$ 0,01 e R$ 1.000.000.000,00.")),
            },
        }
    };
    let limite = valor("limite")?;
    let sublimite = if regime == "3" { valor("sublimite")? } else { None };
    let fora = valor("fora_do_cofre")?;
    let (limite_lei, _, _, _) = limite_da_lei(&regime, ano);
    if let Some(sub) = sublimite {
        if sub >= limite.unwrap_or(limite_lei) {
            return Err(Erro::valor("O sublimite precisa ser menor que o limite."));
        }
    }

    let caminho = arquivo_limite(&dono);
    let mut ini = crate::banco::load_ini(&caminho, false)?;
    ini.garantir_secao("geral");
    ini.por("geral", "data", data);
    ini.por("geral", "amarelo", &amarelo.to_string());
    ini.por("geral", "laranja", &laranja.to_string());
    let secao = ano.to_string();
    ini.garantir_secao(&secao);
    for (opcao, v) in [("limite", limite), ("sublimite", sublimite), ("fora_do_cofre", fora)] {
        match v {
            Some(v) => ini.por(&secao, opcao, &v.to_string()),
            None => {
                ini.remover_opcao(&secao, opcao);
            }
        }
    }
    if ini.itens(&secao).is_empty() {
        ini.remover_secao(&secao);
    }
    crate::banco::save_ini(&caminho, &ini)?;
    crate::registro::info(
        "dashboard",
        &format!(
            "Parâmetros do limite de {} em {ano}: notas pela {}, amarelo a partir de {amarelo}%, laranja a partir de {laranja}%, limite {}{}, receita de fora do Cofre {}.",
            crate::registro::mascarar(&dono),
            if data == "emissao" { "emissão" } else { "competência" },
            if limite.is_some() { "próprio" } else { "da lei" },
            match (regime.as_str(), sublimite.is_some()) {
                ("3", true) => ", sublimite próprio",
                ("3", false) => ", sublimite da lei",
                _ => "",
            },
            if fora.is_some() { "informada" } else { "nenhuma" },
        ),
    );
    limite_parametros(&dono, ano)
}

/// Receita bruta das NFS-e de produção do prestador no ano civil (mais a receita de fora do
/// Cofre que ele informou), comparada ao limite do regime dele (MEI ou ME/EPP), com os
/// parâmetros do termômetro. Não optante: só `{"regime": "1"}`. `hoje` decide a projeção do
/// ano em curso.
pub(crate) fn limite_anual(dono: &str, ano: i32, hoje: NaiveDate) -> Res<Value> {
    let dono_doc = cofre::so_doc(dono);
    let Some((dono, regime)) = regime_com_limite(dono)? else {
        let regime = crate::cadastro::get_prestador_form(&dono_doc)?.opSimpNac;
        return Ok(json!({ "regime": regime }));
    };
    let (Some(inicio), Some(fim)) = (
        NaiveDate::from_ymd_opt(ano, 1, 1),
        NaiveDate::from_ymd_opt(ano, 12, 31),
    ) else {
        return Err(Erro::valor("Ano fora do calendário suportado."));
    };
    let p = ler_parametros(&dono, ano)?;
    let mut meses = [0i64; 12];
    let mut notas = 0u64;
    if cofre::existe() {
        let con = cofre::conn()?;
        let coluna = cofre::coluna_de_data(p.competencia, false);
        let mut st = con.prepare(&format!(
            "SELECT substr({coluna}, 6, 2), sum(CAST(round(vServ * 100) AS INTEGER)), count(*)
             FROM nota
             WHERE dono = ?1 AND emit_doc = ?1 AND amb = '1' AND papel = 'E'
               AND cancelada = 0 AND subst_por = '' AND {coluna} BETWEEN ?2 AND ?3
             GROUP BY 1"
        ))?;
        let mut linhas = st.query(params![dono, inicio.to_string(), fim.to_string()])?;
        while let Some(l) = linhas.next()? {
            let mes: String = l.get(0)?;
            let valor: i64 = l.get::<_, Option<i64>>(1)?.unwrap_or(0);
            let qtd: i64 = l.get(2)?;
            if let Ok(m @ 1..=12) = mes.parse::<usize>() {
                meses[m - 1] += valor;
                notas += qtd.max(0) as u64;
            }
        }
    }
    let receita_cofre: i64 = meses.iter().sum();
    let receita = receita_cofre + p.fora_do_cofre;
    let (limite_lei, fonte, condicional, sublimite_lei) = limite_da_lei(&regime, ano);
    let limite = p.limite.unwrap_or(limite_lei);
    // Um limite próprio abaixo do sublimite (ano de abertura, por exemplo) deixa o sublimite
    // sem sentido no cartão.
    let sublimite = sublimite_lei.map(|lei| p.sublimite.unwrap_or(lei)).filter(|s| *s < limite);
    // Ano em curso: a receita até hoje, no mesmo ritmo, até 31/12. Ano encerrado: a própria.
    let dias_no_ano = fim.ordinal();
    let projecao = if ano < hoje.year() {
        Some(receita)
    } else if ano == hoje.year() && hoje.ordinal() >= DIAS_PARA_PROJECAO {
        Some((receita as i128 * dias_no_ano as i128 / hoje.ordinal() as i128) as i64)
    } else {
        None
    };
    Ok(json!({
        "regime": regime, "ano": ano, "receita": receita, "receita_cofre": receita_cofre,
        "fora_do_cofre": p.fora_do_cofre, "notas": notas, "meses": meses,
        "limite": limite, "sublimite": sublimite, "mensal": limite / 12,
        "limite_proprio": p.limite.is_some(), "sublimite_proprio": p.sublimite.is_some() && regime == "3",
        "fonte": fonte, "condicional": condicional && p.limite.is_none(),
        "projecao": projecao, "encerrado": ano < hoje.year(),
        "competencia": p.competencia, "amarelo": p.amarelo, "laranja": p.laranja,
    }))
}

#[cfg(test)]
mod testes_limite {
    use super::*;

    #[test]
    fn limite_do_mei_por_ano() {
        assert_eq!(limite_mei(2025).0, 8_100_000);
        assert_eq!(limite_mei(2026).0, 8_100_000);
        assert_eq!(limite_mei(2027).0, 11_000_000);
        assert_eq!(limite_mei(2028).0, 14_000_000);
        assert_eq!(limite_mei(2035).0, 14_000_000);
        assert!(!limite_mei(2026).2 && limite_mei(2027).2);
    }
}
