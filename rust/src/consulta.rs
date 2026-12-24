//! Consultas online de CNPJ e CEP, e a lista de municípios do IBGE.
//!
//! - CNPJ: OpenCNPJ; se ele falhar, BrasilAPI e depois Minha Receita (mesmo formato da
//!   BrasilAPI). São dados públicos da Receita Federal. Toda resposta tem de trazer o MESMO CNPJ
//!   que foi pedido; se não trouxer, é descartada e a consulta passa para a fonte seguinte.
//! - CEP: ViaCEP, que também devolve o código IBGE (cMun, 7 dígitos) do município.
//!
//! Devolvem os campos já no vocabulário do cadastro de clientes da NFS-e.
use std::sync::Mutex;

use serde_json::{Map, Value, json};

use crate::erro::{Erro, Res};
use crate::rede::{Resposta, Sessao, Tempo};
use crate::texto::{aparar, only_digits};

// Os endereços da consulta pública rodam também no navegador (consulta_puro.rs).
pub use crate::consulta_puro::{url_consulta_nfse, url_consulta_nfse_completa};
use crate::{caminhos, jsonpy};

const TEMPO: Tempo = Tempo {
    conectar: 5.0,
    ler: 12.0,
};
const IDENTIFICACAO: &str = "Baiacu NFS-e (consulta de cadastro)";

/// O servidor respondeu com erro (4xx/5xx).
fn erro_http(status: u16, motivo: &str, url: &str) -> Erro {
    let lado = if status < 500 { "Client" } else { "Server" };
    Erro::novo(
        "HTTPError",
        format!("{status} {lado} Error: {motivo} for url: {url}"),
    )
    .com_dados(json!({ "status_code": status }))
}

/// É uma falha de CONEXÃO (não chegou a haver resposta)?
fn de_conexao(e: &Erro) -> bool {
    matches!(
        e.tipo,
        "ConnectionError" | "ConnectTimeout" | "SSLError" | "ProxyError"
    )
}

/// IPv4 PRIMEIRO. Esses serviços publicam endereços IPv6 e, numa rede cujo IPv6 não sai para a
/// internet, cada tentativa esperava o tempo de conexão inteiro antes de cair no IPv4 (a
/// consulta ficava 12-24 s parada). Rede só com IPv6: tenta de novo do jeito padrão.
fn get(url: &str) -> Res<Resposta> {
    let cabecalhos = [("Accept", "application/json")];
    match Sessao::nova(None, TEMPO, IDENTIFICACAO, true)?.get(url, &cabecalhos) {
        Err(e) if de_conexao(&e) => {
            Sessao::nova(None, TEMPO, IDENTIFICACAO, false)?.get(url, &cabecalhos)
        }
        outro => outro,
    }
}

fn conferir(r: &Resposta) -> Res<()> {
    if r.status >= 400 {
        Err(erro_http(r.status, &r.motivo, &r.url))
    } else {
        Ok(())
    }
}

fn json_de(r: &Resposta) -> Res<Value> {
    r.json().ok_or_else(|| {
        Erro::novo(
            "JSONDecodeError",
            "Expecting value: line 1 column 1 (char 0)",
        )
    })
}

fn verdadeiro(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// `str(d.get(campo) or "")`.
fn campo(d: &Value, nome: &str) -> String {
    match d.get(nome) {
        v if !verdadeiro(v) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(_)) => "True".into(),
        Some(outro) => jsonpy::dumps(outro, jsonpy::Formato::UTF8),
        None => String::new(),
    }
}

fn ou(a: String, b: String) -> String {
    if a.is_empty() { b } else { a }
}

fn objeto(pares: &[(&str, String)]) -> Value {
    let mut m = Map::new();
    for (k, v) in pares {
        m.insert((*k).to_string(), Value::String(v.clone()));
    }
    Value::Object(m)
}

pub fn consultar_cep(cep: &str) -> Res<Value> {
    let cep = only_digits(cep);
    if cep.chars().count() != 8 {
        return Err(Erro::valor("CEP deve ter 8 dígitos."));
    }
    let r = get(&format!("https://viacep.com.br/ws/{cep}/json/"))?;
    conferir(&r)?;
    let d = json_de(&r)?;
    if verdadeiro(d.get("erro")) {
        return Err(Erro::valor("CEP não encontrado."));
    }
    Ok(endereco_do_cep(cep, &d))
}

/// O endereço do ViaCEP. O "complemento" dele fica de fora: é o trecho da rua que o CEP atende
/// ("de 510/511 a 1118/1119", "lado ímpar"), não o complemento do imóvel, e iria para a nota.
fn endereco_do_cep(cep: String, d: &Value) -> Value {
    objeto(&[
        ("CEP", cep),
        ("xLgr", campo(d, "logradouro")),
        ("xBairro", campo(d, "bairro")),
        ("cidade", campo(d, "localidade")),
        ("uf", campo(d, "uf")),
        ("cMun", campo(d, "ibge")),
    ])
}

fn ibge_do_cep(cep: &str) -> String {
    consultar_cep(cep)
        .ok()
        .and_then(|d| d.get("cMun").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

/// O cadastro não existe nesta base (as bases não atualizam juntas: confere na próxima).
const NAO_ENCONTRADO: &str = "_NaoEncontrado";

/// Data da Receita (AAAA-MM-DD, com ou sem hora, ou DD/MM/AAAA) como AAAA-MM-DD; '' se não for data.
fn data_iso(texto: &str) -> String {
    let t = aparar(texto);
    let t = t.get(..10).unwrap_or(t);
    ["%Y-%m-%d", "%d/%m/%Y"]
        .iter()
        .find_map(|f| chrono::NaiveDate::parse_from_str(t, f).ok())
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// S/N/verdadeiro/falso da Receita; `None` quando o valor não diz.
fn sim_ou_nao(v: Option<&Value>) -> Option<bool> {
    match v? {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match aparar(s).to_uppercase().as_str() {
            "S" | "SIM" | "TRUE" => Some(true),
            "N" | "NAO" | "NÃO" | "FALSE" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Uma opção pelo Simples ou pelo MEI, como a Receita publica. `conhecida` falso: a fonte não
/// trouxe a informação (formato sem o campo).
struct Opcao {
    conhecida: bool,
    marcada: Option<bool>,
    desde: String,
    ate: String,
}

impl Opcao {
    /// Vale hoje? Uma exclusão pode estar agendada: a opção vale até a data dela.
    fn vigente(&self, hoje: &str) -> bool {
        let marcada = self.marcada == Some(true)
            || (self.marcada == Some(false) && !self.ate.is_empty() && self.ate.as_str() > hoje);
        marcada
            && (self.desde.is_empty() || self.desde.as_str() <= hoje)
            && (self.ate.is_empty() || self.ate.as_str() > hoje)
    }

    fn sigla(&self, hoje: &str) -> &'static str {
        match (self.conhecida, self.vigente(hoje)) {
            (false, _) => "",
            (true, true) => "S",
            (true, false) => "N",
        }
    }
}

/// Acrescenta o regime do Simples Nacional na resposta. `opSimpNac` da NFS-e: 2 (MEI), 3 (ME/EPP
/// optante), 1 (não optante) ou '' quando a fonte não informou.
fn com_regime(mut v: Value, simples: Opcao, mei: Opcao, extras: &[(&str, String)]) -> Value {
    let hoje = chrono::Local::now().format("%Y-%m-%d").to_string();
    let op = if mei.conhecida && mei.vigente(&hoje) {
        "2"
    } else if simples.conhecida && simples.vigente(&hoje) {
        "3"
    } else if simples.conhecida {
        "1"
    } else {
        ""
    };
    if let Some(m) = v.as_object_mut() {
        let mut por = |k: &str, valor: String| {
            m.insert(k.to_string(), Value::String(valor));
        };
        por("opSimpNac", op.to_string());
        por("simples", simples.sigla(&hoje).to_string());
        por("simples_desde", simples.desde);
        por("simples_ate", simples.ate);
        por("mei", mei.sigla(&hoje).to_string());
        por("mei_desde", mei.desde);
        por("mei_ate", mei.ate);
        for (k, valor) in extras {
            por(k, valor.clone());
        }
    }
    v
}

/// Formato da BrasilAPI — e da Minha Receita, que é a fonte dela. Sem registro no arquivo do
/// Simples, as duas devolvem `null` na opção: a empresa não é optante.
fn de_brasilapi(d: &Value) -> Res<Value> {
    let opcao = |chave: &str, desde: &str, ate: &str| Opcao {
        conhecida: d.get(chave).is_some(),
        marcada: sim_ou_nao(d.get(chave)),
        desde: data_iso(&campo(d, desde)),
        ate: data_iso(&campo(d, ate)),
    };
    let simples = opcao(
        "opcao_pelo_simples",
        "data_opcao_pelo_simples",
        "data_exclusao_do_simples",
    );
    let mei = opcao(
        "opcao_pelo_mei",
        "data_opcao_pelo_mei",
        "data_exclusao_do_mei",
    );
    // Forma de tributação mais recente (Lucro Presumido, Lucro Real…), quando a base traz.
    let tributacao = d
        .get("regime_tributario")
        .and_then(Value::as_array)
        .and_then(|lista| lista.iter().max_by_key(|r| r.get("ano").and_then(Value::as_i64)))
        .map(|r| {
            let forma = campo(r, "forma_de_tributacao");
            let ano = campo(r, "ano");
            if forma.is_empty() || ano.is_empty() { forma } else { format!("{forma} em {ano}") }
        })
        .unwrap_or_default();
    let extras = [
        ("nome_fantasia", campo(d, "nome_fantasia")),
        ("situacao", campo(d, "descricao_situacao_cadastral")),
        ("porte", campo(d, "porte")),
        ("inicio_atividade", data_iso(&campo(d, "data_inicio_atividade"))),
        ("natureza_juridica", campo(d, "natureza_juridica")),
        ("tributacao", tributacao),
        ("atualizado_em", String::new()),
    ];
    Ok(com_regime(dados_brasilapi(d), simples, mei, &extras))
}

fn dados_brasilapi(d: &Value) -> Value {
    let ibge = only_digits(&campo(d, "codigo_municipio_ibge"));
    objeto(&[
        (
            "xNome",
            ou(campo(d, "razao_social"), campo(d, "nome_fantasia")),
        ),
        ("CEP", only_digits(&campo(d, "cep"))),
        ("xLgr", campo(d, "logradouro")),
        ("nro", campo(d, "numero")),
        ("xCpl", campo(d, "complemento")),
        ("xBairro", campo(d, "bairro")),
        ("cidade", campo(d, "municipio")),
        ("uf", campo(d, "uf")),
        (
            "fone",
            only_digits(&ou(campo(d, "ddd_telefone_1"), campo(d, "telefone"))),
        ),
        ("email", campo(d, "email")),
        (
            "cMun",
            if ibge.chars().count() == 7 {
                ibge
            } else {
                String::new()
            },
        ),
    ])
}

/// Formato do OpenCNPJ (api.opencnpj.org). O código de município dele é o da Receita (SIAFI),
/// não o do IBGE: o cMun sai do CEP, como nas outras fontes quando falta.
fn de_opencnpj(d: &Value) -> Res<Value> {
    let opcao = |chave: &str, desde: &str, ate: &str| Opcao {
        conhecida: d.get(chave).is_some(),
        marcada: sim_ou_nao(d.get(chave)),
        desde: data_iso(&campo(d, desde)),
        ate: data_iso(&campo(d, ate)),
    };
    let simples = opcao("opcao_simples", "data_opcao_simples", "data_exclusao_simples");
    let mei = opcao("opcao_mei", "data_opcao_mei", "data_exclusao_mei");
    let extras = [
        ("nome_fantasia", campo(d, "nome_fantasia")),
        ("situacao", campo(d, "situacao_cadastral")),
        ("porte", campo(d, "porte_empresa")),
        ("inicio_atividade", data_iso(&campo(d, "data_inicio_atividade"))),
        ("natureza_juridica", campo(d, "natureza_juridica")),
        ("tributacao", String::new()),
        ("atualizado_em", String::new()),
    ];
    Ok(com_regime(dados_opencnpj(d), simples, mei, &extras))
}

fn dados_opencnpj(d: &Value) -> Value {
    // "telefones": [{ddd, numero, is_fax}]: o primeiro que não é fax.
    let fone = d
        .get("telefones")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|t| !verdadeiro(t.get("is_fax")))
        .map(|t| only_digits(&format!("{}{}", campo(t, "ddd"), campo(t, "numero"))))
        .find(|f| !f.is_empty())
        .unwrap_or_default();
    let limpo = |k: &str| campo(d, k).split_whitespace().collect::<Vec<_>>().join(" ");
    objeto(&[
        ("xNome", ou(limpo("razao_social"), limpo("nome_fantasia"))),
        ("CEP", only_digits(&campo(d, "cep"))),
        ("xLgr", limpo("logradouro")),
        ("nro", limpo("numero")),
        ("xCpl", limpo("complemento")),
        ("xBairro", limpo("bairro")),
        ("cidade", limpo("municipio")),
        ("uf", limpo("uf")),
        ("fone", fone),
        ("email", campo(d, "email")),
        ("cMun", String::new()),
    ])
}

/// O CNPJ que a resposta diz ser (só letras e dígitos, em maiúsculas). Número sem os zeros à
/// esquerda volta aos 14 caracteres.
fn cnpj_da_resposta(d: &Value) -> String {
    let bruto: String = campo(d, "cnpj")
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if !bruto.is_empty() && bruto.len() < 14 && bruto.bytes().all(|b| b.is_ascii_digit()) {
        format!("{bruto:0>14}")
    } else {
        bruto
    }
}

/// A resposta é de outro CNPJ (ou não diz de qual é): descartada.
const OUTRO_CNPJ: &str = "_OutroCnpj";

/// Formato da resposta de uma fonte de CNPJ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatoCnpj {
    OpenCnpj,
    /// BrasilAPI e Minha Receita.
    BrasilApi,
}

/// Fontes da consulta de CNPJ, na ordem em que são tentadas: (nome, endereço, formato).
pub const FONTES_CNPJ: [(&str, &str, FormatoCnpj); 3] = [
    ("OpenCNPJ", "https://api.opencnpj.org/", FormatoCnpj::OpenCnpj),
    (
        "BrasilAPI",
        "https://brasilapi.com.br/api/cnpj/v1/",
        FormatoCnpj::BrasilApi,
    ),
    ("Minha Receita", "https://minhareceita.org/", FormatoCnpj::BrasilApi),
];

/// Dados cadastrais do CNPJ. Se um serviço estiver fora do ar, tenta o seguinte; só falha quando
/// nenhum responde. Além do endereço e dos contatos, traz o regime do Simples Nacional (`opSimpNac`,
/// `simples`, `mei` e as datas), o porte, a situação e o início da atividade.
pub fn consultar_cnpj(cnpj: &str) -> Res<Value> {
    consultar_cnpj_em(cnpj, &FONTES_CNPJ)
}

/// A consulta de CNPJ numa lista de fontes escolhida (os testes usam servidores locais).
pub fn consultar_cnpj_em(cnpj: &str, fontes: &[(&str, &str, FormatoCnpj)]) -> Res<Value> {
    // CNPJ pode ser ALFANUMÉRICO: ficam os dígitos e as letras de A a Z.
    let cnpj: String = cnpj
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if cnpj.len() != 14 {
        return Err(Erro::valor("CNPJ deve ter 14 caracteres."));
    }
    let mut falhas: Vec<String> = Vec::new();
    let mut nao_encontrado = false;
    for &(nome, url, formato) in fontes {
        let tentativa = (|| -> Res<Value> {
            let r = get(&format!("{url}{cnpj}"))?;
            if r.status == 400 || r.status == 404 {
                return Err(Erro::novo(NAO_ENCONTRADO, ""));
            }
            conferir(&r)?;
            let d = json_de(&r)?;
            let devolvido = cnpj_da_resposta(&d);
            if devolvido != cnpj {
                crate::registro::aviso(
                    "consulta",
                    &format!(
                        "{nome} respondeu com dados de outro CNPJ ({}); resposta descartada",
                        if devolvido.is_empty() { "sem CNPJ".to_string() } else { crate::registro::mascarar(&devolvido) }
                    ),
                );
                return Err(Erro::novo(OUTRO_CNPJ, ""));
            }
            match formato {
                FormatoCnpj::OpenCnpj => de_opencnpj(&d),
                FormatoCnpj::BrasilApi => de_brasilapi(&d),
            }
        })();
        let mut out = match tentativa {
            Ok(v) => v,
            Err(e) if e.tipo == NAO_ENCONTRADO => {
                nao_encontrado = true;
                continue;
            }
            Err(e) if e.tipo == OUTRO_CNPJ => {
                falhas.push(format!("{nome}: dados de outro CNPJ"));
                continue;
            }
            Err(e)
                if crate::rede::erro_de_rede(&e)
                    || matches!(e.tipo, "HTTPError" | "JSONDecodeError" | "ValueError") =>
            {
                let status = e.dado("status_code").as_u64();
                falhas.push(format!(
                    "{nome}: {}",
                    status
                        .map(|s| format!("erro {s}"))
                        .unwrap_or_else(|| e.tipo.to_string())
                ));
                continue;
            }
            Err(e) => return Err(e),
        };
        let texto = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        if texto(&out, "cMun").is_empty() && texto(&out, "CEP").chars().count() == 8 {
            let ibge = ibge_do_cep(&texto(&out, "CEP"));
            if let Some(m) = out.as_object_mut() {
                m.insert("cMun".into(), Value::String(ibge));
            }
        }
        if let Some(m) = out.as_object_mut() {
            m.insert("fonte".into(), Value::String(nome.to_string()));
        }
        return Ok(out);
    }
    if nao_encontrado {
        return Err(Erro::valor("CNPJ não encontrado."));
    }
    Err(Erro::runtime(format!(
        "os serviços de consulta estão indisponíveis no momento ({}). Tente de novo em instantes.",
        falhas.join("; ")
    )))
}

// --------------------------------------------------------------------------------------------- //
// Municípios (IBGE) — lista Cidade/UF do cadastro de clientes
// --------------------------------------------------------------------------------------------- //
static MUNICIPIOS: Mutex<Option<Vec<(String, String, String)>>> = Mutex::new(None);

/// Baixa a lista completa do IBGE. Sem rede/erro, devolve vazio (a tela cai para texto livre na
/// Cidade).
fn baixar_municipios() -> Vec<(String, String, String)> {
    let baixar = || -> Res<Vec<(String, String, String)>> {
        let r = Sessao::nova(None, Tempo::igual(15.0), "BaiacuNFSe", false)?.get(
            "https://servicodados.ibge.gov.br/api/v1/localidades/municipios",
            &[],
        )?;
        conferir(&r)?;
        let lista = json_de(&r)?;
        let mut out = Vec::new();
        for m in lista.as_array().into_iter().flatten() {
            let mut uf = String::new();
            for caminho in [
                ["microrregiao", "mesorregiao", "UF"],
                ["regiao-imediata", "regiao-intermediaria", "UF"],
            ] {
                let mut no = Some(m);
                for chave in caminho {
                    no = no
                        .and_then(|n| n.get(chave))
                        .filter(|n| verdadeiro(Some(n)));
                }
                if let Some(n) = no {
                    uf = campo(n, "sigla");
                    break;
                }
            }
            let (cod, nome) = (campo(m, "id"), campo(m, "nome"));
            if !cod.is_empty() && !nome.is_empty() {
                out.push((cod, nome, uf));
            }
        }
        out.sort_by(|a, b| (&a.1, &a.2).cmp(&(&b.1, &b.2)));
        Ok(out)
    };
    baixar().unwrap_or_default()
}

/// Municípios do IBGE como (código, nome, UF), ordenados por nome. Baixados UMA vez e guardados
/// em configs/municipios.json (+ memória do processo).
pub fn listar_municipios() -> Vec<(String, String, String)> {
    let mut guardado = MUNICIPIOS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = guardado.as_ref() {
        return m.clone();
    }
    let arquivo = caminhos::recurso(&["configs"]).join("municipios.json");
    let do_arquivo = std::fs::read(&arquivo)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| {
            let mut out = Vec::new();
            for item in v.as_array()? {
                let t = |i: usize| {
                    item.get(i).map(|x| {
                        x.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| x.to_string())
                    })
                };
                out.push((t(0)?, t(1)?, t(2)?));
            }
            Some(out)
        });
    let dados = match do_arquivo {
        Some(d) => d,
        None => {
            // sem o arquivo (1ª vez) ou arquivo estragado
            let d = baixar_municipios();
            if !d.is_empty() {
                let v: Vec<Value> = d.iter().map(|(c, n, u)| json!([c, n, u])).collect();
                if let Some(pai) = arquivo.parent() {
                    let _ = std::fs::create_dir_all(pai);
                }
                let _ = std::fs::write(
                    &arquivo,
                    jsonpy::dumps(&Value::Array(v), jsonpy::Formato::UTF8),
                );
            }
            d
        }
    };
    // Falhou baixar? NÃO guarda o vazio para sempre — tenta de novo na próxima chamada.
    if !dados.is_empty() {
        *guardado = Some(dados.clone());
    }
    dados
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn o_trecho_da_rua_nao_vira_complemento() {
        for trecho in ["de 510/511 a 1118/1119", "lado ímpar", "até 1000 - lado par", ""] {
            let d = json!({"cep": "90010-000", "logradouro": "Rua de Teste", "complemento": trecho, "bairro": "Centro",
                "localidade": "Porto Alegre", "uf": "RS", "ibge": "4314902"});
            let e = endereco_do_cep("90010000".into(), &d);
            assert!(e.get("xCpl").is_none(), "{e}");
            assert_eq!((e["xLgr"].as_str(), e["xBairro"].as_str(), e["cMun"].as_str()), (Some("Rua de Teste"), Some("Centro"), Some("4314902")));
        }
        // O complemento do cadastro da empresa, na consulta do CNPJ, continua vindo.
        let empresa = dados_brasilapi(&json!({"razao_social": "EMPRESA DE TESTE LTDA", "complemento": "SALA 302"}));
        assert_eq!(empresa["xCpl"], "SALA 302");
        assert_eq!(dados_opencnpj(&json!({"complemento": " SALA   302 "}))["xCpl"], "SALA 302");
    }
}
