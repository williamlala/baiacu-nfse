//! Domínios IBS/CBS e listas de serviço da NFS-e.
//!
//! Três tabelas tributárias têm versões e são escolhidas por ambiente (Produção e
//! Homologação), no cartão "Tabelas tributárias" de Configurações › Emissão:
//! - `indop`: indicador da operação (cIndOp);
//! - `classtrib`: CST × classificação tributária (cClassTrib) da NFS-e;
//! - `anexo8`: correlação Item LC 116 × NBS × cIndOp × cClassTrib (Anexo VIII). A SE/CGNFS-e
//!   diz que é um trabalho inicial: a correlação ORIENTA (filtra as listas e gera avisos).
//!
//! Versões disponíveis:
//! - "Receita": fotografias do banco da calculadora oficial do IBS/CBS, com a vigência de cada
//!   linha. A de produção alimenta Produção; a do piloto, Homologação. O programa traz uma de
//!   cada (configs/tabelas_receita.json) e o botão Atualizar baixa as novas (catalogo_fontes.rs)
//!   para logs/tabelas/, guardando até 3 por ambiente.
//! - Fixas: as planilhas publicadas, guardadas em configs/ (Anexo C, Anexo VII, Conformidade
//!   Fácil e Anexo VIII). Também são o último recurso quando nada mais está disponível.
//!
//! Cada nota usa a tabela vigente na data de competência; o cadastro usa a data de hoje. Um
//! código fora da tabela escolhida vira aviso, nunca bloqueio: só o formato bloqueia.
//!
//! O portal não é consultado durante uma emissão, para que uma indisponibilidade não altere o
//! XML. No modo Cliente, as tabelas vêm do servidor (`usar_tabelas_do_servidor`) e o
//! computador não baixa nada.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};

#[cfg(not(target_arch = "wasm32"))]
use crate::caminhos;
use crate::erro::{Erro, Res};

#[cfg(not(target_arch = "wasm32"))]
pub use crate::catalogo_fontes::{atualizar_tabelas, correlacoes_do_anexo};

/// As três tabelas com versão, na ordem do cartão.
pub const TABELAS: [&str; 3] = ["indop", "classtrib", "anexo8"];
pub const AMBIENTES: [&str; 2] = ["1", "2"];
/// Fotografias da Receita guardadas por ambiente (as escolhidas nunca são apagadas).
const GUARDAR_POR_AMBIENTE: usize = 3;
const ARQ_ESCOLHA: &str = "escolha.json";
const ARQ_ULTIMA: &str = "ultima_atualizacao.json";
const ARQ_RECEITA_EMBUTIDA: &str = "tabelas_receita.json";

/// Versões fixas: (id, arquivo em configs, tabela, nome no log, data de publicação no gov.br).
/// A tela mostra só a data; a da Conformidade Fácil é a da consulta (`consultado_em`).
const FIXAS: [(&str, &str, &str, &str, &str); 4] = [
    ("fixa-anexo-c", "indic_op.json", "indop", "Anexo C v1.01 (fixa)", "2026-08-13"),
    ("fixa-anexo-vii", "indop_anexo_vii.json", "indop", "Anexo VII v1.03 (fixa)", "2026-10-01"),
    ("fixa-cff", "rtc_classificacoes.json", "classtrib", "Conformidade Fácil (fixa)", ""),
    ("fixa-anexo-viii", "correlacao_nbs.json", "anexo8", "Anexo VIII v1.02.00 (fixa)", "2026-10-26"),
];

pub fn nome_tabela(tabela: &str) -> &'static str {
    match tabela {
        "indop" => "Indicador da operação (cIndOp)",
        "classtrib" => "CST e classificação tributária (cClassTrib)",
        _ => "Correlação NBS (Anexo VIII)",
    }
}

pub fn nome_ambiente(amb: &str) -> &'static str {
    if amb == "2" { "Homologação" } else { "Produção" }
}

/// "2" fica "2"; qualquer outra coisa é produção.
fn amb_de(amb: &str) -> &'static str {
    if amb.trim() == "2" { "2" } else { "1" }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn hoje() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// No navegador não há relógio no núcleo: a data vem da tela a cada chamada (`wasm.rs`).
#[cfg(target_arch = "wasm32")]
pub fn hoje() -> String {
    crate::wasm::hoje()
}

/// AAAA-MM-DD válido (o resto do texto, como a hora, é ignorado).
pub fn data_valida(s: &str) -> bool {
    s.len() >= 10 && chrono::NaiveDate::parse_from_str(&s[..10], "%Y-%m-%d").is_ok()
}

/// A data da consulta: a informada (AAAA-MM-DD…) ou hoje.
fn data_de(data: &str) -> String {
    if data_valida(data) { data[..10].to_string() } else { hoje() }
}

pub fn data_br(iso: &str) -> String {
    if data_valida(iso) { format!("{}/{}/{}", &iso[8..10], &iso[5..7], &iso[..4]) } else { iso.to_string() }
}

/// "26/11/26": o nome de uma versão na tela.
pub fn data_curta(iso: &str) -> String {
    if data_valida(iso) { format!("{}/{}/{}", &iso[8..10], &iso[5..7], &iso[2..4]) } else { iso.to_string() }
}

fn tabela_de(caminho: &Path) -> Value {
    std::fs::read(caminho)
        .ok()
        .and_then(|b| serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).ok())
        .unwrap_or(Value::Null)
}

#[cfg(not(target_arch = "wasm32"))]
fn tabela(arquivo: &str) -> Value {
    tabela_de(&caminhos::recurso(&["configs", arquivo]))
}

/// No navegador, as mesmas tabelas de `configs`, embutidas na compilação do núcleo.
#[cfg(target_arch = "wasm32")]
fn tabela(arquivo: &str) -> Value {
    let texto = match arquivo {
        "tabelas_receita.json" => include_str!("../../configs/tabelas_receita.json"),
        "indic_op.json" => include_str!("../../configs/indic_op.json"),
        "indop_anexo_vii.json" => include_str!("../../configs/indop_anexo_vii.json"),
        "rtc_classificacoes.json" => include_str!("../../configs/rtc_classificacoes.json"),
        "correlacao_nbs.json" => include_str!("../../configs/correlacao_nbs.json"),
        "cod_tribut_nac.json" => include_str!("../../configs/cod_tribut_nac.json"),
        "cod_tribut_nac_nt009.json" => include_str!("../../configs/cod_tribut_nac_nt009.json"),
        "item_nbs.json" => include_str!("../../configs/item_nbs.json"),
        _ => return Value::Null,
    };
    serde_json::from_str(texto.trim_start_matches('\u{feff}')).unwrap_or(Value::Null)
}

/// Onde ficam as tabelas baixadas e a escolha das versões.
pub fn pasta_tabelas() -> PathBuf {
    crate::registro::pasta_logs_dados().join("tabelas")
}

fn t<'a>(item: &'a Value, campo: &str) -> &'a str {
    item.get(campo).and_then(Value::as_str).unwrap_or("")
}

pub fn so_digitos(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// Item da LC 116 só com dígitos, cada parte com 2: "1.01" e "01.01" → "0101".
pub fn item_digitos(item: &str) -> String {
    if item.contains('.') {
        item.split('.')
            .map(|p| format!("{:0>2}", so_digitos(p)))
            .collect()
    } else {
        so_digitos(item)
    }
}

// ------------------------------------------------------------------------------------------- //
// Linhas e versões
// ------------------------------------------------------------------------------------------- //
/// Vigência de uma linha (AAAA-MM-DD, as duas pontas incluídas); vazio = sem limite.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Vigencia {
    pub ini: String,
    pub fim: String,
}

impl Vigencia {
    pub fn vale(&self, data: &str) -> bool {
        (self.ini.is_empty() || self.ini.as_str() <= data) && (self.fim.is_empty() || data <= self.fim.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Indop {
    pub codigo: String,
    pub tipo: String,
    pub local: String,
    pub vig: Vigencia,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Classe {
    pub cst: String,
    pub cst_nome: String,
    pub codigo: String,
    pub descricao: String,
    pub vig: Vigencia,
}

/// Linha do Anexo VIII, com o item da LC 116 só com dígitos.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Correl {
    pub item: String,
    pub nbs: String,
    pub indop: String,
    pub cclass: String,
    pub vig: Vigencia,
}

#[derive(Clone, Debug, Default)]
pub struct Tabelas {
    pub indop: Option<Vec<Indop>>,
    pub classtrib: Option<Vec<Classe>>,
    pub anexo8: Option<Vec<Correl>>,
}

impl Tabelas {
    pub fn tem(&self, tabela: &str) -> bool {
        match tabela {
            "indop" => self.indop.is_some(),
            "classtrib" => self.classtrib.is_some(),
            _ => self.anexo8.is_some(),
        }
    }

    pub fn quantidade(&self, tabela: &str) -> usize {
        match tabela {
            "indop" => self.indop.as_ref().map_or(0, Vec::len),
            "classtrib" => self.classtrib.as_ref().map_or(0, Vec::len),
            _ => self.anexo8.as_ref().map_or(0, Vec::len),
        }
    }

    /// Linhas em JSON compacto: indop [código, tipo, local, ini, fim]; classtrib [cst, nome do
    /// CST, código, descrição, ini, fim]; anexo8 [item, NBS, cIndOp, cClassTrib, ini, fim].
    pub fn para_json(&self, so: Option<&BTreeSet<&str>>) -> serde_json::Map<String, Value> {
        let quer = |t: &str| so.is_none_or(|s| s.contains(t));
        let mut m = serde_json::Map::new();
        if let Some(l) = self.indop.as_ref().filter(|_| quer("indop")) {
            m.insert("indop".into(), l.iter().map(|i| json!([i.codigo, i.tipo, i.local, i.vig.ini, i.vig.fim])).collect());
        }
        if let Some(l) = self.classtrib.as_ref().filter(|_| quer("classtrib")) {
            m.insert(
                "classtrib".into(),
                l.iter().map(|c| json!([c.cst, c.cst_nome, c.codigo, c.descricao, c.vig.ini, c.vig.fim])).collect(),
            );
        }
        if let Some(l) = self.anexo8.as_ref().filter(|_| quer("anexo8")) {
            m.insert("anexo8".into(), l.iter().map(|c| json!([c.item, c.nbs, c.indop, c.cclass, c.vig.ini, c.vig.fim])).collect());
        }
        m
    }

    pub fn de_json(v: &Value) -> Tabelas {
        let linhas = |k: &str| -> Option<Vec<Vec<String>>> {
            v.get(k).and_then(Value::as_array).map(|a| {
                a.iter()
                    .filter_map(Value::as_array)
                    .map(|l| l.iter().map(|c| c.as_str().unwrap_or("").to_string()).collect())
                    .collect()
            })
        };
        let c = |l: &[String], i: usize| l.get(i).cloned().unwrap_or_default();
        let vig = |l: &[String], i: usize| Vigencia { ini: c(l, i), fim: c(l, i + 1) };
        Tabelas {
            indop: linhas("indop").map(|ls| {
                ls.iter()
                    .map(|l| Indop { codigo: c(l, 0), tipo: c(l, 1), local: c(l, 2), vig: vig(l, 3) })
                    .collect()
            }),
            classtrib: linhas("classtrib").map(|ls| {
                ls.iter()
                    .map(|l| Classe { cst: c(l, 0), cst_nome: c(l, 1), codigo: c(l, 2), descricao: c(l, 3), vig: vig(l, 4) })
                    .collect()
            }),
            anexo8: linhas("anexo8").map(|ls| {
                ls.iter()
                    .map(|l| Correl {
                        item: item_digitos(&c(l, 0)),
                        nbs: so_digitos(&c(l, 1)),
                        indop: so_digitos(&c(l, 2)),
                        cclass: so_digitos(&c(l, 3)),
                        vig: vig(l, 4),
                    })
                    .collect()
            }),
        }
    }

    /// Resumo (SHA-256) das linhas: a identidade de uma fotografia que não veio de um banco.
    pub fn resumo(&self) -> String {
        use sha2::{Digest, Sha256};
        let texto = serde_json::to_vec(&Value::Object(self.para_json(None))).unwrap_or_default();
        hex::encode(Sha256::digest(texto))
    }
}

#[derive(Clone, Debug)]
pub struct Versao {
    pub id: String,
    /// "receita" (fotografia da calculadora oficial) ou "fixa" (planilha publicada).
    pub tipo: String,
    /// Ambiente da fotografia da Receita ("1" ou "2"); vazio nas fixas (servem aos dois).
    pub ambiente: String,
    /// Nome técnico, só para o log ("Receita · 26/11/2026", "Anexo C v1.01 (fixa)"). A tela
    /// mostra a data (`rotulo_tela`).
    pub rotulo: String,
    /// fonte, origem (pacote|api), versao_db, data_db, data_pacote, sha256, crc32, tamanho,
    /// baixado_em, conferencia; nas fixas, data (publicação).
    pub meta: Value,
    /// Veio com o programa (configs/): não pode ser apagada.
    pub embutida: bool,
    pub tabelas: Tabelas,
}

impl Versao {
    fn conferida(&self) -> bool {
        self.tipo == "fixa" || self.embutida || self.meta["conferencia"]["ok"] == true
    }

    /// Ordem das fotografias da Receita: a mais nova primeiro.
    fn chave_data(&self) -> (String, String) {
        (t(&self.meta, "data_pacote").to_string(), t(&self.meta, "baixado_em").to_string())
    }

    /// Data da versão (AAAA-MM-DD): a de publicação das fixas, a do pacote da Receita ou, pela
    /// API, a da consulta.
    pub fn data(&self) -> String {
        let d = if self.tipo == "fixa" {
            t(&self.meta, "data")
        } else if t(&self.meta, "origem") == "api" {
            t(&self.meta, "baixado_em")
        } else {
            t(&self.meta, "data_pacote")
        };
        d.chars().take(10).collect()
    }

    /// O nome da versão na tela: só a data ("26/11/26").
    pub fn rotulo_tela(&self) -> String {
        data_curta(&self.data())
    }

    pub fn para_json(&self, so: Option<&BTreeSet<&str>>) -> Value {
        let mut m = serde_json::Map::new();
        m.insert("formato".into(), json!(1));
        m.insert("id".into(), json!(self.id));
        m.insert("tipo".into(), json!(self.tipo));
        m.insert("ambiente".into(), json!(self.ambiente));
        m.insert("rotulo".into(), json!(self.rotulo));
        m.insert("meta".into(), self.meta.clone());
        m.extend(self.tabelas.para_json(so));
        Value::Object(m)
    }

    pub fn de_json(v: &Value, embutida: bool) -> Option<Versao> {
        let id = t(v, "id");
        if id.is_empty() || v["formato"] != 1 {
            return None;
        }
        let tipo = t(v, "tipo");
        let meta = v.get("meta").cloned().unwrap_or_else(|| json!({}));
        let mut versao = Versao {
            id: id.to_string(),
            tipo: if tipo == "fixa" { "fixa" } else { "receita" }.to_string(),
            ambiente: if tipo == "fixa" { String::new() } else { amb_de(t(v, "ambiente")).to_string() },
            rotulo: t(v, "rotulo").to_string(),
            meta,
            embutida,
            tabelas: Tabelas::de_json(v),
        };
        if versao.rotulo.is_empty() {
            versao.rotulo = rotulo_receita(&versao.meta, embutida);
        }
        Some(versao)
    }
}

/// "Receita · 26/11/2026" (data do pacote) ou "Receita (API) · 06/12/2026" (data da consulta).
pub fn rotulo_receita(meta: &Value, embutida: bool) -> String {
    let base = if t(meta, "origem") == "api" {
        format!("Receita (API) · {}", data_br(&t(meta, "baixado_em").chars().take(10).collect::<String>()))
    } else {
        format!("Receita · {}", data_br(t(meta, "data_pacote")))
    };
    if embutida { format!("{base} (do programa)") } else { base }
}

/// As versões fixas, das planilhas guardadas em configs/.
fn versoes_fixas() -> Vec<Versao> {
    let mut out = Vec::new();
    for (id, arquivo, tabela_id, rotulo, publicada) in FIXAS {
        let v = tabela(arquivo);
        let mut tabelas = Tabelas::default();
        let sem = Vigencia::default;
        match tabela_id {
            "indop" => {
                tabelas.indop = v.get("operacoes").and_then(Value::as_array).map(|a| {
                    a.iter()
                        .map(|i| Indop {
                            codigo: t(i, "codigo").into(),
                            tipo: t(i, "tipo").into(),
                            local: t(i, "local").into(),
                            vig: sem(),
                        })
                        .collect()
                })
            }
            "classtrib" => {
                tabelas.classtrib = v.get("classificacoes").and_then(Value::as_array).map(|a| {
                    a.iter()
                        .map(|i| Classe {
                            cst: t(i, "cst").into(),
                            cst_nome: t(i, "cst_nome").into(),
                            codigo: t(i, "codigo").into(),
                            descricao: t(i, "descricao").into(),
                            vig: sem(),
                        })
                        .collect()
                })
            }
            _ => {
                tabelas.anexo8 = v.get("correlacoes").and_then(Value::as_array).map(|a| {
                    a.iter()
                        .filter_map(|l| {
                            let c = |i: usize| l.get(i).and_then(Value::as_str).unwrap_or("");
                            let linha = Correl {
                                item: item_digitos(c(0)),
                                nbs: so_digitos(c(1)),
                                indop: so_digitos(c(2)),
                                cclass: so_digitos(c(3)),
                                vig: sem(),
                            };
                            (!linha.item.is_empty() && !linha.nbs.is_empty() && !linha.cclass.is_empty()).then_some(linha)
                        })
                        .collect()
                })
            }
        }
        if !tabelas.tem(tabela_id) {
            continue;
        }
        let consultado = t(&v, "consultado_em");
        let rotulo = if tabela_id == "classtrib" && data_valida(consultado) {
            format!("Conformidade Fácil {} (fixa)", data_br(consultado))
        } else {
            rotulo.to_string()
        };
        out.push(Versao {
            id: id.into(),
            tipo: "fixa".into(),
            ambiente: String::new(),
            rotulo,
            meta: json!({"fonte": t(&v, "fonte"), "versao": t(&v, "versao"), "consultado_em": consultado,
                "data": if publicada.is_empty() { consultado } else { publicada }}),
            embutida: true,
            tabelas,
        });
    }
    out
}

/// A fixa usada quando nada mais serve: Anexo C em produção e Anexo VII em homologação.
fn fixa_padrao(amb: &str, tabela: &str) -> &'static str {
    match tabela {
        "indop" if amb == "2" => "fixa-anexo-vii",
        "indop" => "fixa-anexo-c",
        "classtrib" => "fixa-cff",
        _ => "fixa-anexo-viii",
    }
}

// ------------------------------------------------------------------------------------------- //
// Estado: versões conhecidas e escolha por ambiente
// ------------------------------------------------------------------------------------------- //
#[derive(Clone, Debug, Default)]
pub struct Escolha {
    pub revisao: u64,
    /// ambiente → tabela → id da versão (o que o usuário escolheu ou o Atualizar definiu).
    pub por_ambiente: BTreeMap<String, BTreeMap<String, String>>,
}

impl Escolha {
    fn de_json(v: &Value) -> Escolha {
        let mut e = Escolha { revisao: v["revisao"].as_u64().unwrap_or(0), ..Default::default() };
        for amb in AMBIENTES {
            for tabela in TABELAS {
                if let Some(id) = v[amb][tabela].as_str().filter(|s| !s.is_empty()) {
                    e.por_ambiente.entry(amb.into()).or_default().insert(tabela.into(), id.into());
                }
            }
        }
        e
    }

    fn para_json(&self) -> Value {
        let mut m = serde_json::Map::new();
        m.insert("revisao".into(), json!(self.revisao));
        for (amb, t) in &self.por_ambiente {
            m.insert(amb.clone(), json!(t));
        }
        Value::Object(m)
    }
}

#[derive(Debug, Default)]
pub struct Estado {
    pub versoes: Vec<Arc<Versao>>,
    pub escolha: Escolha,
    /// Veio do servidor (modo Cliente).
    pub do_servidor: bool,
}

impl Estado {
    fn versao(&self, id: &str) -> Option<&Arc<Versao>> {
        self.versoes.iter().find(|v| v.id == id)
    }

    fn serve(v: &Versao, amb: &str, tabela: &str) -> bool {
        v.tabelas.tem(tabela) && (v.ambiente.is_empty() || v.ambiente == amb)
    }

    /// Fotografias da Receita de um ambiente, da mais nova para a mais velha.
    fn receitas(&self, amb: &str) -> Vec<&Arc<Versao>> {
        let mut r: Vec<_> = self.versoes.iter().filter(|v| v.tipo == "receita" && v.ambiente == amb).collect();
        r.sort_by_key(|v| std::cmp::Reverse(v.chave_data()));
        r
    }

    /// A versão padrão de uma tabela: a fotografia da Receita mais nova e conferida do
    /// ambiente; sem ela, a fixa.
    fn padrao(&self, amb: &str, tabela: &str) -> Option<&Arc<Versao>> {
        self.receitas(amb)
            .into_iter()
            .find(|v| v.conferida() && v.tabelas.tem(tabela))
            .or_else(|| self.versao(fixa_padrao(amb, tabela)))
    }

    /// A versão em uso de uma tabela num ambiente.
    pub fn escolhida(&self, amb: &str, tabela: &str) -> Option<&Arc<Versao>> {
        let amb = amb_de(amb);
        self.escolha
            .por_ambiente
            .get(amb)
            .and_then(|m| m.get(tabela))
            .and_then(|id| self.versao(id))
            .filter(|v| Self::serve(v, amb, tabela))
            .or_else(|| self.padrao(amb, tabela))
    }

    fn ids_em_uso(&self) -> BTreeMap<String, BTreeMap<String, String>> {
        let mut m = BTreeMap::new();
        for amb in AMBIENTES {
            for tabela in TABELAS {
                if let Some(v) = self.escolhida(amb, tabela) {
                    m.entry(amb.to_string()).or_insert_with(BTreeMap::new).insert(tabela.to_string(), v.id.clone());
                }
            }
        }
        m
    }
}

fn ler_escolha() -> Escolha {
    Escolha::de_json(&tabela_de(&pasta_tabelas().join(ARQ_ESCOLHA)))
}

/// Grava um JSON na pasta das tabelas por arquivo temporário: um arquivo pela metade nunca
/// substitui o anterior.
pub fn gravar_json(arquivo: &str, v: &Value, bonito: bool) -> Res<()> {
    let pasta = pasta_tabelas();
    std::fs::create_dir_all(&pasta)?;
    let tmp = pasta.join(format!(".{arquivo}.tmp"));
    let bytes = if bonito { serde_json::to_vec_pretty(v)? } else { serde_json::to_vec(v)? };
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, pasta.join(arquivo)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
}

fn carregar_estado() -> Estado {
    let mut versoes: Vec<Arc<Versao>> = Vec::new();
    let embutidas = tabela(ARQ_RECEITA_EMBUTIDA);
    for v in embutidas["versoes"].as_array().into_iter().flatten() {
        if let Some(v) = Versao::de_json(v, true) {
            versoes.push(Arc::new(v));
        }
    }
    if let Ok(ler) = std::fs::read_dir(pasta_tabelas()) {
        let mut nomes: Vec<PathBuf> = ler
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("receita-") && n.ends_with(".json"))
            })
            .collect();
        nomes.sort();
        for p in nomes {
            match Versao::de_json(&tabela_de(&p), false) {
                Some(v) if v.tipo == "receita" && !versoes.iter().any(|x| x.id == v.id) => versoes.push(Arc::new(v)),
                Some(_) => {}
                None => crate::registro::aviso("catalogo", &format!("Tabela ilegível ignorada: {}", p.display())),
            }
        }
    }
    versoes.extend(versoes_fixas().into_iter().map(Arc::new));
    Estado { versoes, escolha: ler_escolha(), do_servidor: false }
}

/// Muda quando alguém (este processo, o serviço de dados ou outra janela) grava a escolha ou
/// uma versão nova: a escolha é regravada a cada mudança e a pasta muda ao ganhar arquivo.
type Marca = Option<(SystemTime, u64, Option<SystemTime>)>;

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
fn marca_atual() -> Marca {
    let pasta = pasta_tabelas();
    let m = std::fs::metadata(pasta.join(ARQ_ESCOLHA)).ok();
    let pasta_mod = std::fs::metadata(&pasta).and_then(|m| m.modified()).ok();
    Some((m.as_ref().and_then(|m| m.modified().ok()).unwrap_or(SystemTime::UNIX_EPOCH), m.map_or(0, |m| m.len()), pasta_mod))
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
struct Cache {
    estado: Arc<Estado>,
    marca: Marca,
    conferido: Instant,
}

static CACHE: RwLock<Option<Cache>> = RwLock::new(None);
static DO_SERVIDOR: RwLock<Option<Arc<Estado>>> = RwLock::new(None);
/// Intervalo em que o disco não é consultado de novo (as consultas da tela são síncronas).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
const RECONFERIR: Duration = Duration::from_secs(2);

fn ler<T>(l: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn escrever<T>(l: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// As versões e a escolha em uso (as do servidor, no modo Cliente).
pub fn estado() -> Arc<Estado> {
    if let Some(e) = ler(&DO_SERVIDOR).as_ref() {
        return Arc::clone(e);
    }
    estado_local()
}

/// As versões e a escolha gravadas neste computador (baixar, escolher e guardar mexem nelas,
/// mesmo quando a tela usa as do servidor).
#[cfg(not(target_arch = "wasm32"))]
pub fn estado_local() -> Arc<Estado> {
    if let Some(c) = ler(&CACHE).as_ref()
        && c.conferido.elapsed() < RECONFERIR
    {
        return Arc::clone(&c.estado);
    }
    let marca = marca_atual();
    if let Some(c) = escrever(&CACHE).as_mut()
        && c.marca == marca
    {
        c.conferido = Instant::now();
        return Arc::clone(&c.estado);
    }
    let e = Arc::new(carregar_estado());
    *escrever(&CACHE) = Some(Cache { estado: Arc::clone(&e), marca, conferido: Instant::now() });
    e
}

/// No navegador não há disco para reconferir: as tabelas que vieram com o programa, lidas uma
/// vez (as em uso chegam do servidor por `usar_tabelas_do_servidor`).
#[cfg(target_arch = "wasm32")]
pub fn estado_local() -> Arc<Estado> {
    static LOCAL: OnceLock<Arc<Estado>> = OnceLock::new();
    Arc::clone(LOCAL.get_or_init(|| Arc::new(carregar_estado())))
}

/// Esquece as tabelas em memória: a próxima consulta relê o disco.
pub fn recarregar() {
    *escrever(&CACHE) = None;
}

type AoMudar = Box<dyn Fn() + Send + Sync>;
/// Aviso de mudança para quem acompanha (o servidor avisa os computadores conectados).
static AO_MUDAR: RwLock<Option<AoMudar>> = RwLock::new(None);

/// Quem deve saber quando a escolha ou as versões mudam (substitui o anterior).
pub fn ao_mudar(f: impl Fn() + Send + Sync + 'static) {
    *escrever(&AO_MUDAR) = Some(Box::new(f));
}

pub(crate) fn mudou() {
    recarregar();
    if let Some(f) = ler(&AO_MUDAR).as_ref() {
        f();
    }
}

// ------------------------------------------------------------------------------------------- //
// Consultas (ambiente + data)
// ------------------------------------------------------------------------------------------- //
pub type Opcoes = Vec<(String, String)>;

fn indops_vigentes(e: &Estado, amb: &str, data: &str) -> Vec<Indop> {
    let mut vistos = BTreeSet::new();
    let mut out: Vec<Indop> = e
        .escolhida(amb, "indop")
        .and_then(|v| v.tabelas.indop.as_ref())
        .into_iter()
        .flatten()
        .filter(|i| i.vig.vale(data) && vistos.insert(i.codigo.clone()))
        .cloned()
        .collect();
    out.sort_by(|a, b| a.codigo.cmp(&b.codigo));
    out
}

fn classes_vigentes(e: &Estado, amb: &str, data: &str) -> Vec<Classe> {
    let mut vistos = BTreeSet::new();
    let mut out: Vec<Classe> = e
        .escolhida(amb, "classtrib")
        .and_then(|v| v.tabelas.classtrib.as_ref())
        .into_iter()
        .flatten()
        .filter(|c| c.vig.vale(data) && vistos.insert((c.cst.clone(), c.codigo.clone())))
        .cloned()
        .collect();
    out.sort_by(|a, b| (&a.cst, &a.codigo).cmp(&(&b.cst, &b.codigo)));
    out
}

fn rotulo_indop_de(i: &Indop) -> String {
    let partes: Vec<&str> = [i.codigo.as_str(), i.tipo.trim(), i.local.trim()].into_iter().filter(|s| !s.is_empty()).collect();
    partes.join(" - ")
}

/// (código, "código - tipo - local") do indicador da operação vigente na data.
pub fn indop_options(amb: &str, data: &str) -> Opcoes {
    let data = data_de(data);
    indops_vigentes(&estado(), amb, &data).iter().map(|i| (i.codigo.clone(), rotulo_indop_de(i))).collect()
}

/// (CST, "CST - nome"), em ordem de código.
pub fn cst_options(amb: &str, data: &str) -> Opcoes {
    let data = data_de(data);
    let mut nomes: BTreeMap<String, String> = BTreeMap::new();
    for c in classes_vigentes(&estado(), amb, &data) {
        nomes.entry(c.cst).or_insert(c.cst_nome);
    }
    nomes.into_iter().map(|(c, n)| (c.clone(), format!("{c} - {n}"))).collect()
}

/// (código, "código - descrição") das classificações de um CST.
pub fn class_options(amb: &str, data: &str, cst: &str) -> Opcoes {
    let data = data_de(data);
    classes_vigentes(&estado(), amb, &data)
        .into_iter()
        .filter(|c| c.cst == cst)
        .map(|c| (c.codigo.clone(), format!("{} - {}", c.codigo, c.descricao)))
        .collect()
}

/// Procura um rótulo primeiro nas versões em uso e depois em todas (o resumo de uma nota antiga
/// mostra o texto mesmo que o código tenha saído da tabela).
fn em_qualquer_versao<T>(achar: impl Fn(&Versao) -> Option<T>) -> Option<T> {
    let e = estado();
    let mut em_uso: Vec<&Arc<Versao>> = Vec::new();
    for amb in AMBIENTES {
        for tabela in TABELAS {
            em_uso.extend(e.escolhida(amb, tabela));
        }
    }
    em_uso.iter().find_map(|v| achar(v)).or_else(|| e.versoes.iter().find_map(|v| achar(v)))
}

/// "código - tipo - local" de um indicador da operação (vazio se nenhuma tabela o conhece).
pub fn rotulo_indop(codigo: &str) -> String {
    em_qualquer_versao(|v| v.tabelas.indop.as_ref()?.iter().find(|i| i.codigo == codigo).map(rotulo_indop_de)).unwrap_or_default()
}

/// "CST - nome" de uma situação tributária do IBS/CBS (vazio se nenhuma tabela a conhece).
pub fn rotulo_cst(cst: &str) -> String {
    em_qualquer_versao(|v| {
        v.tabelas.classtrib.as_ref()?.iter().find(|c| c.cst == cst).map(|c| format!("{} - {}", c.cst, c.cst_nome))
    })
    .unwrap_or_default()
}

/// "código - descrição" de uma classificação tributária do IBS/CBS (vazio se não está em
/// nenhuma tabela).
pub fn classtrib_rotulo(codigo: &str) -> String {
    em_qualquer_versao(|v| {
        v.tabelas.classtrib.as_ref()?.iter().find(|c| c.codigo == codigo).map(|c| format!("{} - {}", c.codigo, c.descricao))
    })
    .unwrap_or_default()
}

/// Formato do indicador da operação: 6 dígitos.
pub fn formato_indop(codigo: &str) -> bool {
    codigo.len() == 6 && codigo.bytes().all(|b| b.is_ascii_digit())
}

/// Formato de CST (3 dígitos) e cClassTrib (6 dígitos, começando pelo CST).
pub fn formato_classificacao(cst: &str, codigo: &str) -> bool {
    cst.len() == 3
        && cst.bytes().all(|b| b.is_ascii_digit())
        && codigo.len() == 6
        && codigo.bytes().all(|b| b.is_ascii_digit())
        && codigo.starts_with(cst)
}

pub fn valid_indop(amb: &str, data: &str, codigo: &str) -> bool {
    let data = data_de(data);
    indops_vigentes(&estado(), amb, &data).iter().any(|i| i.codigo == codigo)
}

pub fn valid_classification(amb: &str, data: &str, cst: &str, codigo: &str) -> bool {
    let data = data_de(data);
    classes_vigentes(&estado(), amb, &data).iter().any(|c| c.cst == cst && c.codigo == codigo)
}

// ---- listas fixas do serviço (não mudam de versão) --------------------------------------- //
fn lista(
    arquivo: &'static str,
    chave: &'static str,
    guarda: &'static OnceLock<Vec<Value>>,
) -> &'static [Value] {
    guarda.get_or_init(|| tabela(arquivo).get(chave).and_then(Value::as_array).cloned().unwrap_or_default())
}

/// A tabela de produção mais os códigos que só existem no leiaute novo da NFS-e (NT 009), de um
/// arquivo à parte: a fotografia da tabela de produção continua igual à oficial.
fn lista_com_novos(
    arquivo: &'static str,
    novos: &'static str,
    chave: &'static str,
    guarda: &'static OnceLock<Vec<Value>>,
) -> &'static [Value] {
    guarda.get_or_init(|| {
        let ler = |nome: &str| tabela(nome).get(chave).and_then(Value::as_array).cloned().unwrap_or_default();
        let mut itens = ler(arquivo);
        for novo in ler(novos) {
            if !itens.iter().any(|i| t(i, "codigo") == t(&novo, "codigo")) {
                itens.push(novo);
            }
        }
        itens
    })
}

fn tributacao_nacional() -> &'static [Value] {
    static T: OnceLock<Vec<Value>> = OnceLock::new();
    lista_com_novos("cod_tribut_nac.json", "cod_tribut_nac_nt009.json", "tributacao_nacional", &T)
}

fn nbs() -> &'static [Value] {
    static T: OnceLock<Vec<Value>> = OnceLock::new();
    lista("item_nbs.json", "nbs", &T)
}

/// (código, "00.00.00 - descrição") da tributação nacional.
pub fn tribnac_options() -> &'static Opcoes {
    static O: OnceLock<Opcoes> = OnceLock::new();
    O.get_or_init(|| {
        tributacao_nacional()
            .iter()
            .map(|i| {
                let c: Vec<char> = t(i, "codigo").chars().collect();
                let parte = |a: usize, b: usize| c.iter().skip(a).take(b.saturating_sub(a)).collect::<String>();
                let resto: String = c.iter().skip(4).collect();
                (t(i, "codigo").to_string(), format!("{}.{}.{} - {}", parte(0, 2), parte(2, 4), resto, t(i, "descricao")))
            })
            .collect()
    })
}

/// (código, "código - descrição") dos itens da NBS.
pub fn nbs_options() -> &'static Opcoes {
    static O: OnceLock<Opcoes> = OnceLock::new();
    O.get_or_init(|| {
        nbs()
            .iter()
            .map(|i| {
                let (c, d) = (t(i, "codigo"), t(i, "descricao"));
                (c.to_string(), if d.is_empty() { c.to_string() } else { format!("{c} - {d}") })
            })
            .collect()
    })
}

/// Deixa tabelas e rótulos prontos para a sessão.
pub fn preload() {
    let _ = estado();
    tribnac_options();
    nbs_options();
}

pub fn valid_tribnac(codigo: &str) -> bool {
    tributacao_nacional().iter().any(|i| t(i, "codigo") == codigo)
}

pub fn valid_nbs(codigo: &str) -> bool {
    nbs().iter().any(|i| t(i, "codigo") == codigo)
}

// ------------------------------------------------------------------------------------------- //
// Compatibilidade tributária (Anexo VIII) e avisos
// ------------------------------------------------------------------------------------------- //
/// "0101" → "01.01"; "990201" → "99.02.01".
fn item_formatado(item: &str) -> String {
    item.as_bytes().chunks(2).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(".")
}

/// CST da tributação integral: a regra geral do IBS/CBS (LC 214/2025, art. 4º). O Anexo VIII
/// às vezes só lista as exceções de um NBS (ex.: construção 1.0101.11.00 traz só reduções),
/// então as classificações deste CST nunca são escondidas nem geram aviso.
const CST_INTEGRAL: &str = "000";

/// O que o Anexo VIII escolhido diz de um NBS na data: indicadores de operação, classificações
/// e CSTs que combinam com ele (só os que existem nas tabelas escolhidas; a tributação integral
/// sempre entra) e se o item do cTribNac aparece ligado a ele. `conhecido` = false: o NBS não
/// está no anexo e nada é filtrado. `nbs`: na locação de imóvel (99.03.xx), os NBS que o anexo liga ao
/// código, os únicos que a nota aceita; nos outros serviços fica vazio (o anexo só orienta).
pub fn compatibilidade(amb: &str, data: &str, nbs: &str, trib_nac: &str) -> Value {
    let data = data_de(data);
    let (nbs, trib_nac) = (so_digitos(nbs), so_digitos(trib_nac));
    let e = estado();
    let anexo = e.escolhida(amb, "anexo8").and_then(|v| v.tabelas.anexo8.as_ref());
    let linhas: Vec<&Correl> = anexo.into_iter().flatten().filter(|l| l.nbs == nbs && l.vig.vale(&data)).collect();
    let ops: BTreeSet<String> = indops_vigentes(&e, amb, &data).into_iter().map(|i| i.codigo).collect();
    let todas = classes_vigentes(&e, amb, &data);
    let indop: BTreeSet<&str> = linhas.iter().map(|l| l.indop.as_str()).filter(|c| ops.contains(*c)).collect();
    let mut classes: BTreeSet<&str> =
        linhas.iter().map(|l| l.cclass.as_str()).filter(|c| todas.iter().any(|x| x.codigo == *c)).collect();
    if !linhas.is_empty() {
        classes.extend(todas.iter().filter(|c| c.cst == CST_INTEGRAL).map(|c| c.codigo.as_str()));
    }
    let csts: BTreeSet<&str> = todas.iter().filter(|c| classes.contains(c.codigo.as_str())).map(|c| c.cst.as_str()).collect();
    let itens: BTreeSet<String> = linhas.iter().map(|l| item_formatado(&l.item)).collect();
    let item_ok = trib_nac.is_empty() || linhas.is_empty() || linhas.iter().any(|l| trib_nac.starts_with(l.item.as_str()));
    let do_item: BTreeSet<&str> = if trib_nac.starts_with("9903") {
        anexo
            .into_iter()
            .flatten()
            .filter(|l| trib_nac.starts_with(l.item.as_str()) && l.vig.vale(&data) && valid_nbs(&l.nbs))
            .map(|l| l.nbs.as_str())
            .collect()
    } else {
        BTreeSet::new()
    };
    json!({
        "conhecido": !linhas.is_empty(),
        "indop": indop,
        "cclasstrib": classes,
        "csts": csts,
        "itens": itens,
        "item_ok": item_ok,
        "nbs": do_item,
    })
}

/// Avisos (não bloqueiam) de uma combinação que o Anexo VIII não prevê. Vazio quando o NBS
/// não está no anexo ou quando a combinação aparece nele.
pub fn avisos_correlacao(amb: &str, data: &str, trib_nac: &str, nbs: &str, indop: &str, cclass: &str) -> Vec<String> {
    let nbs_d = so_digitos(nbs);
    if nbs_d.is_empty() {
        return Vec::new();
    }
    let c = compatibilidade(amb, data, &nbs_d, trib_nac);
    if c["conhecido"] != true {
        return Vec::new();
    }
    let lista = |k: &str| -> Vec<String> {
        c[k].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    };
    let mut avisos = Vec::new();
    if c["item_ok"] == false {
        let trib = so_digitos(trib_nac);
        avisos.push(format!(
            "O NBS {nbs_d} não aparece ligado ao item {} da LC 116 no Anexo VIII (itens previstos: {}).",
            item_formatado(&trib[..trib.len().min(4)]),
            lista("itens").join(", ")
        ));
    }
    let indops = lista("indop");
    if !indop.is_empty() && !indops.is_empty() && !indops.iter().any(|i| i == indop) {
        avisos.push(format!(
            "O indicador da operação {indop} não está previsto para o NBS {nbs_d} no Anexo VIII (previstos: {}).",
            indops.join(", ")
        ));
    }
    let classes = lista("cclasstrib");
    let integral = cclass.starts_with(CST_INTEGRAL) && cclass.len() == 6;
    if !cclass.is_empty() && !integral && !classes.is_empty() && !classes.iter().any(|i| i == cclass) {
        avisos.push(format!(
            "A classificação tributária {cclass} não está prevista para o NBS {nbs_d} no Anexo VIII (previstas: {}).",
            classes.join(", ")
        ));
    }
    avisos
}

/// Avisos (não bloqueiam) de códigos que não estão na tabela escolhida para o ambiente,
/// vigente na data. Só o formato errado bloqueia (no cadastro e na emissão).
pub fn avisos_tabelas(amb: &str, data: &str, indop: &str, cst: &str, cclass: &str) -> Vec<String> {
    let data = data_de(data);
    let e = estado();
    let quando = format!("{} em {}", nome_ambiente(amb_de(amb)), data_br(&data));
    // "na tabela de 26/11/26 usada em Produção em 05/12/2026"
    let tabela_de = |tabela: &str| {
        e.escolhida(amb, tabela).map(|v| format!("na tabela de {} usada", v.rotulo_tela())).unwrap_or_else(|| "na tabela usada".into())
    };
    let mut avisos = Vec::new();
    if formato_indop(indop) && !indops_vigentes(&e, amb, &data).iter().any(|i| i.codigo == indop) {
        avisos.push(format!(
            "O indicador da operação {indop} não está {} em {quando}. Confira o código antes de emitir.",
            tabela_de("indop")
        ));
    }
    if formato_classificacao(cst, cclass) && !classes_vigentes(&e, amb, &data).iter().any(|c| c.cst == cst && c.codigo == cclass) {
        avisos.push(format!(
            "A classificação tributária {cclass} (CST {cst}) não está {} em {quando}. Confira o código antes de emitir.",
            tabela_de("classtrib")
        ));
    }
    avisos
}

// ------------------------------------------------------------------------------------------- //
// Situação, escolha e retenção
// ------------------------------------------------------------------------------------------- //
/// A conferência de uma versão, para o log (a tela mostra só a data da versão). Sem ponto
/// final: quem monta a frase fecha a pontuação.
pub(crate) fn resumo_conferencia(v: &Versao) -> String {
    if v.tipo == "fixa" {
        return "planilha publicada no gov.br, sem alterações".into();
    }
    let c = &v.meta["conferencia"];
    if c.is_object() {
        let partes: Vec<String> = TABELAS.iter().filter_map(|t| c[*t]["texto"].as_str().map(str::to_string)).collect();
        let cabeca = if c["ok"] == true { "conferida" } else { "com divergência" };
        let quando = c["em"].as_str().map(|d| format!(" em {}", data_br(d))).unwrap_or_default();
        format!("{cabeca}{quando}: {}", partes.join("; "))
    } else if v.embutida {
        "conferida antes de sair com o programa".into()
    } else {
        "não conferida".into()
    }
}

fn versao_para_tela(v: &Versao) -> Value {
    let tabelas: Vec<&str> = TABELAS.iter().copied().filter(|t| v.tabelas.tem(t)).collect();
    json!({
        "id": v.id,
        "rotulo": v.rotulo_tela(),
        "data": v.data(),
        "ambiente": v.ambiente,
        "tabelas": tabelas,
        "conferida": v.conferida(),
    })
}

/// A versão mais recente (pela data) que serve à tabela no ambiente, entre as conferidas.
/// Na mesma data, a da Receita.
fn mais_recente<'a>(e: &'a Estado, amb: &str, tabela: &str) -> Option<&'a Arc<Versao>> {
    e.versoes
        .iter()
        .filter(|v| Estado::serve(v, amb, tabela) && v.conferida())
        .max_by_key(|v| (v.data(), v.tipo == "receita", v.chave_data()))
}

/// O que o cartão mostra: versões por tabela e ambiente (com a data como nome), a escolha em
/// uso, a mais recente de cada lista, a revisão (para a escolha concorrente) e o resultado da
/// última atualização.
pub fn situacao_tabelas() -> Value {
    let e = estado();
    let mut versoes: Vec<&Arc<Versao>> = Vec::new();
    for amb in AMBIENTES {
        versoes.extend(e.receitas(amb));
    }
    versoes.extend(e.versoes.iter().filter(|v| v.tipo == "fixa"));
    let mut recentes = serde_json::Map::new();
    for amb in AMBIENTES {
        let por_tabela: serde_json::Map<String, Value> =
            TABELAS.iter().filter_map(|t| mais_recente(&e, amb, t).map(|v| (t.to_string(), json!(v.id)))).collect();
        recentes.insert(amb.to_string(), Value::Object(por_tabela));
    }
    json!({
        "revisao": e.escolha.revisao,
        "do_servidor": e.do_servidor,
        "tabelas": TABELAS.iter().map(|t| json!({"id": t, "nome": nome_tabela(t)})).collect::<Vec<_>>(),
        "ambientes": AMBIENTES.iter().map(|a| json!({"id": a, "nome": nome_ambiente(a)})).collect::<Vec<_>>(),
        "escolha": e.ids_em_uso(),
        "mais_recente": recentes,
        "versoes": versoes.iter().map(|v| versao_para_tela(v)).collect::<Vec<_>>(),
        "ultima": tabela_de(&pasta_tabelas().join(ARQ_ULTIMA)),
    })
}

static TRAVA_ESCOLHA: Mutex<()> = Mutex::new(());

pub(crate) fn travar_escolha() -> std::sync::MutexGuard<'static, ()> {
    TRAVA_ESCOLHA.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Escolhe a versão de uma tabela num ambiente. `revisao` é a que a tela mostrava: se outra
/// pessoa mudou a escolha nesse meio-tempo, nada é gravado e a tela recebe a situação atual.
pub fn escolher_versao(amb: &str, tabela: &str, id: &str, revisao: Option<u64>) -> Res<Value> {
    if !AMBIENTES.contains(&amb) || !TABELAS.contains(&tabela) {
        return Err(Erro::valor("Ambiente ou tabela inválidos."));
    }
    let _trava = travar_escolha();
    recarregar();
    let e = estado_local();
    if let Some(r) = revisao
        && r != e.escolha.revisao
    {
        return Err(Erro::novo(
            "RevisaoDesatualizada",
            "Outra pessoa mudou as tabelas tributárias enquanto esta tela estava aberta. A tela foi atualizada: confira e escolha de novo.",
        )
        .com_dados(json!({"situacao": situacao_tabelas()})));
    }
    let v = e.versao(id).ok_or_else(|| Erro::nao_encontrado("Essa versão da tabela não está mais disponível."))?;
    if !Estado::serve(v, amb, tabela) {
        return Err(Erro::valor("Essa versão não serve para esta tabela neste ambiente."));
    }
    let mut escolha = e.escolha.clone();
    escolha.revisao += 1;
    escolha.por_ambiente.entry(amb.into()).or_default().insert(tabela.into(), id.into());
    gravar_json(ARQ_ESCOLHA, &escolha.para_json(), true)?;
    crate::registro::info(
        "catalogo",
        &format!(
            "Tabela {} de {}: passou a usar a de {} ({}, {id}; {}).",
            nome_tabela(tabela),
            nome_ambiente(amb),
            v.rotulo_tela(),
            v.rotulo,
            resumo_conferencia(v)
        ),
    );
    mudou();
    Ok(situacao_tabelas())
}

/// Depois de baixar uma fotografia nova da Receita: as tabelas do ambiente que usavam uma
/// fotografia da Receita (ou nenhuma escolha) passam para a nova; uma fixa escolhida à mão
/// continua. Grava a escolha (nova revisão) mesmo sem troca, para os outros processos relerem.
pub fn adotar_versao_nova(amb: &str, id: &str, conferida: bool) -> Res<Vec<String>> {
    let _trava = travar_escolha();
    recarregar();
    let e = estado_local();
    let mut escolha = e.escolha.clone();
    let mut trocadas = Vec::new();
    if conferida && let Some(nova) = e.versao(id) {
        for tabela in TABELAS {
            if !nova.tabelas.tem(tabela) {
                continue;
            }
            let atual = escolha.por_ambiente.get(amb).and_then(|m| m.get(tabela)).and_then(|i| e.versao(i));
            if atual.is_none_or(|v| v.tipo == "receita") && atual.is_none_or(|v| v.id != id) {
                escolha.por_ambiente.entry(amb.into()).or_default().insert(tabela.into(), id.into());
                trocadas.push(tabela.to_string());
            }
        }
    }
    escolha.revisao += 1;
    gravar_json(ARQ_ESCOLHA, &escolha.para_json(), true)?;
    Ok(trocadas)
}

/// Guarda até 3 fotografias baixadas por ambiente (além das escolhidas e das do programa).
pub fn podar() {
    let _trava = travar_escolha();
    recarregar();
    let e = estado_local();
    let em_uso: BTreeSet<String> = e.ids_em_uso().values().flat_map(|m| m.values().cloned()).collect();
    let escolhidas: BTreeSet<String> = e.escolha.por_ambiente.values().flat_map(|m| m.values().cloned()).collect();
    for amb in AMBIENTES {
        let baixadas: Vec<&Arc<Versao>> = e.receitas(amb).into_iter().filter(|v| !v.embutida).collect();
        for v in baixadas.into_iter().skip(GUARDAR_POR_AMBIENTE) {
            if em_uso.contains(&v.id) || escolhidas.contains(&v.id) {
                continue;
            }
            let caminho = pasta_tabelas().join(format!("{}.json", v.id));
            if std::fs::remove_file(&caminho).is_ok() {
                crate::registro::info("catalogo", &format!("Fotografia antiga das tabelas apagada: {}", v.id));
            }
        }
    }
    recarregar();
}

/// Grava uma fotografia da Receita (se ainda não existe) e devolve o id.
pub fn gravar_versao(v: &Versao) -> Res<()> {
    gravar_json(&format!("{}.json", v.id), &v.para_json(None), false)
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn gravar_ultima(v: &Value) {
    if let Err(e) = gravar_json(ARQ_ULTIMA, v, true) {
        crate::registro::aviso("catalogo", &format!("Resultado da atualização não gravado: {}", e.msg));
    }
}

// ------------------------------------------------------------------------------------------- //
// Modo Cliente: as tabelas vêm do servidor
// ------------------------------------------------------------------------------------------- //
/// As versões em uso (só as tabelas escolhidas de cada uma) e a escolha, para os computadores
/// conectados ao servidor usarem as mesmas tabelas.
pub fn tabelas_em_uso() -> Value {
    let e = estado_local();
    let ids = e.ids_em_uso();
    let mut por_versao: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for m in ids.values() {
        for (tabela, id) in m {
            let tabela = TABELAS.iter().copied().find(|t| t == tabela).unwrap_or("anexo8");
            por_versao.entry(id.clone()).or_default().insert(tabela);
        }
    }
    let versoes: Vec<Value> = por_versao
        .iter()
        .filter_map(|(id, tabelas)| e.versao(id).map(|v| v.para_json(Some(tabelas))))
        .collect();
    json!({"revisao": e.escolha.revisao, "escolha": ids, "versoes": versoes})
}

/// Passa a usar as tabelas recebidas do servidor (`dados` nulo: volta às deste computador).
pub fn usar_tabelas_do_servidor(dados: &Value) -> Res<Value> {
    if dados.is_null() {
        *escrever(&DO_SERVIDOR) = None;
        return Ok(json!({"ok": true}));
    }
    let versoes: Vec<Arc<Versao>> = dados["versoes"]
        .as_array()
        .ok_or_else(|| Erro::valor("O servidor não mandou as tabelas tributárias."))?
        .iter()
        .filter_map(|v| Versao::de_json(v, false).map(Arc::new))
        .collect();
    let mut escolha = Escolha::de_json(&dados["escolha"]);
    escolha.revisao = dados["revisao"].as_u64().unwrap_or(0);
    let estado = Estado { versoes, escolha, do_servidor: true };
    for amb in AMBIENTES {
        for tabela in TABELAS {
            if estado.escolha.por_ambiente.get(amb).and_then(|m| m.get(tabela)).and_then(|id| estado.versao(id)).is_none() {
                return Err(Erro::valor("As tabelas tributárias recebidas do servidor estão incompletas."));
            }
        }
    }
    let revisao = estado.escolha.revisao;
    *escrever(&DO_SERVIDOR) = Some(Arc::new(estado));
    Ok(json!({"ok": true, "revisao": revisao}))
}

#[cfg(test)]
mod testes {
    use super::*;

    fn vig(ini: &str, fim: &str) -> Vigencia {
        Vigencia { ini: ini.into(), fim: fim.into() }
    }

    #[test]
    fn vigencia_inclui_as_duas_pontas() {
        let v = vig("2026-01-01", "2026-12-06");
        assert!(v.vale("2026-01-01") && v.vale("2026-12-06"));
        assert!(!v.vale("2025-12-31") && !v.vale("2026-12-07"));
        assert!(Vigencia::default().vale("1900-01-01"));
        assert!(vig("2026-12-07", "").vale("2099-01-01"));
    }

    #[test]
    fn item_da_lista_so_com_digitos() {
        assert_eq!(item_digitos("1.01"), "0101");
        assert_eq!(item_digitos("01.01"), "0101");
        assert_eq!(item_digitos("99.05.01"), "990501");
        assert_eq!(item_digitos("0101"), "0101");
    }

    #[test]
    fn formato_dos_codigos() {
        assert!(formato_indop("010101"));
        assert!(!formato_indop("01010") && !formato_indop("01010a"));
        assert!(formato_classificacao("000", "000001"));
        assert!(!formato_classificacao("200", "000001"));
        assert!(!formato_classificacao("00", "000001"));
    }

    #[test]
    fn tabelas_vao_e_voltam_em_json() {
        let t = Tabelas {
            indop: Some(vec![Indop { codigo: "010101".into(), tipo: "Bem".into(), local: "Lugar".into(), vig: vig("2026-12-07", "") }]),
            classtrib: Some(vec![Classe {
                cst: "000".into(),
                cst_nome: "Integral".into(),
                codigo: "000001".into(),
                descricao: "Tudo".into(),
                vig: vig("2026-01-01", ""),
            }]),
            anexo8: Some(vec![Correl {
                item: "0101".into(),
                nbs: "115021000".into(),
                indop: "100301".into(),
                cclass: "000001".into(),
                vig: vig("", ""),
            }]),
        };
        let v = Value::Object(t.para_json(None));
        let de_volta = Tabelas::de_json(&v);
        assert_eq!(de_volta.indop, t.indop);
        assert_eq!(de_volta.classtrib, t.classtrib);
        assert_eq!(de_volta.anexo8, t.anexo8);
        assert_eq!(de_volta.resumo(), t.resumo());
        let so: BTreeSet<&str> = ["indop"].into();
        let parcial = Tabelas::de_json(&Value::Object(t.para_json(Some(&so))));
        assert!(parcial.indop.is_some() && parcial.classtrib.is_none() && parcial.anexo8.is_none());
    }
}
