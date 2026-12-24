//! Emissão da NFS-e: pré-visualização (monta e valida, sem assinar nem enviar) e o caminho
//! completo — config final → DPS → validação → assinatura → envio → nota autorizada no banco de
//! notas —, a fila de contingência, a substituição e o cancelamento.
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Mutex;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{Datelike, NaiveDate};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::cadastro::{self, ServicoForm};
use crate::certificado::Material;
use crate::config_dps::{self, Contexto, Forcados};
use crate::erro::{Erro, Res};
use crate::ini::Ini;
use crate::rede::{self, Sessao, Tempo};
use crate::texto::{aparar, chave_nfse_completa, only_chave, only_doc, parse_iso_date};
use crate::{assinatura, banco, caminhos, cofre, dps_xml, jsonpy, pyfmt, registro, validacao, xml};

/// Tempo máximo (segundos) de cada chamada à SEFIN.
const TEMPO_SEFIN: f64 = 60.0;
const IDENTIFICACAO: &str = config_dps::EMISSOR;

/// Serializa emissões: evita corrida no contador de numeração (ex.: duplo-clique no botão).
static TRAVA: Mutex<()> = Mutex::new(());

fn travar() -> std::sync::MutexGuard<'static, ()> {
    TRAVA.lock().unwrap_or_else(|e| e.into_inner())
}

// --------------------------------------------------------------------------------------------- //
// Erros da emissão (o `tipo` é o nome de sempre; os detalhes vão em `dados`)
// --------------------------------------------------------------------------------------------- //
/// Erro durante a emissão, com o caminho do registro para diagnóstico.
pub fn erro_de_emissao(
    msg: impl Into<String>,
    log_path: Option<&str>,
    numero_atual: Option<&str>,
) -> Erro {
    Erro::novo("EmissionError", msg)
        .com_dados(json!({ "log_path": log_path, "current_nfse_number": numero_atual }))
}

/// REJEIÇÃO de negócio da SEFIN (HTTP 4xx) — não é reenviável. Leva o corpo para quem chamou
/// inspecionar os códigos de erro (ex.: E0014 = DPS duplicada).
fn rejeitada(msg: String, status: Option<i64>, corpo: &Value) -> Erro {
    Erro::novo("EmissionRejected", msg).com_dados(json!({ "status_code": status, "body": corpo }))
}

/// Rejeição de negócio com códigos da SEFIN (HTTP 400/422), sem ser a E0014 (DPS já existe).
fn rejeicao_definitiva(e: &Erro) -> bool {
    if e.tipo != "EmissionRejected" || !matches!(e.dado("status_code").as_i64(), Some(400 | 422)) {
        return false;
    }
    let codigos = codigos_erro(e.dado("body"));
    !codigos.is_empty() && !codigos.iter().any(|c| c == "E0014")
}

/// A SEFIN respondeu a ESTE envio recusando-o, sem processar a DPS: qualquer HTTP 4xx (403 do
/// certificado, rejeição de negócio, rota inexistente…), exceto 408 e 429, que pedem nova
/// tentativa, e exceto a E0014, que diz que esta DPS já virou NFS-e.
fn recusa_sem_processamento(e: &Erro) -> bool {
    e.tipo == "EmissionRejected" && !codigos_erro(e.dado("body")).iter().any(|c| c == "E0014")
}

/// O envio não chegou a ser processado pela SEFIN: o pedido nem saiu do computador, ou a SEFIN
/// respondeu 408/429 (pediu para tentar depois).
fn envio_nao_chegou(e: &Erro) -> bool {
    e.tipo == "TransmissionPending" && e.dado("nunca_chegou") == &Value::Bool(true)
}

/// Acrescenta um dado ao erro, preservando os que ele já leva.
fn com_dado(mut e: Erro, nome: &str, valor: Value) -> Erro {
    let mut dados = e.dados.take().map(|d| *d).unwrap_or_else(|| json!({}));
    if !dados.is_object() {
        dados = json!({});
    }
    dados[nome] = valor;
    e.com_dados(dados)
}

/// Falha de TRANSMISSÃO (sem internet / SEFIN indisponível): a DPS foi construída, validada e
/// ASSINADA, mas o envio não foi aceito por indisponibilidade — dá para reenviar depois (fila de
/// contingência). Leva o que a fila precisa. `chave` preenchida = a SEFIN JÁ ACEITOU a nota (só
/// o pós-aceite falhou): o reenvio não retransmite, apenas conclui.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pendencia {
    pub n_dps: String,
    pub serie: String,
    pub id_dps: String,
    pub tp_amb: String,
    /// A DPS assinada, em base64.
    pub signed_xml: String,
    /// O TEXTO da config final (para reenviar pela fila).
    pub shadow_config: String,
    pub status_code: Option<i64>,
    pub log_path: Option<String>,
    pub chave: String,
    /// A mensagem do erro que a originou.
    pub mensagem: String,
    /// O certificado que assinou a DPS (o próprio ou o de um procurador): o reenvio usa o mesmo.
    pub cert: String,
    /// true = a SEFIN certamente não processou este envio (o pedido nem saiu, ou ela respondeu
    /// 408/429). Se o usuário desistir da DPS, o número volta sem precisar consultar a SEFIN.
    pub nunca_chegou: bool,
}

fn pendente(msg: String, p: Pendencia) -> Erro {
    let p = Pendencia {
        mensagem: msg.clone(),
        ..p
    };
    Erro::novo("TransmissionPending", msg).com_dados(serde_json::to_value(p).unwrap_or(Value::Null))
}

fn substituicao_pendente(msg: impl Into<String>) -> Erro {
    Erro::novo("SubstituicaoPendente", msg)
}

// --------------------------------------------------------------------------------------------- //
// Registro de cada emissão (caixa-preta em logs/emissoes, para perícia)
// --------------------------------------------------------------------------------------------- //
const PARTES_SENSIVEIS: [&str; 11] = [
    "senha",
    "password",
    "pass",
    "secret",
    "token",
    "authorization",
    "cookie",
    "pfx_password",
    "private_key",
    "key_pem",
    "cert_pem",
];
/// Os registros de emissão com mais dias que isto são apagados na emissão seguinte.
const RETENCAO_DIAS: u64 = 90;

fn sha_hex(dados: &[u8]) -> String {
    hex::encode(Sha256::digest(dados))
}

/// Tira do que vai para o registro o que não deve ficar lá: segredos, o payload e textos longos.
pub fn sanitizar(v: &Value, chave_pai: &str) -> Value {
    let minuscula = chave_pai.to_lowercase();
    if PARTES_SENSIVEIS.iter().any(|p| minuscula.contains(p)) {
        return json!("***REDACTED***");
    }
    match v {
        Value::String(s) if chave_pai == "dpsXmlGZipB64" => {
            let ascii: String = s.chars().filter(char::is_ascii).collect();
            json!({ "__redacted_payload__": true, "length": s.chars().count(), "sha256": sha_hex(ascii.as_bytes()) })
        }
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| (k.clone(), sanitizar(x, k)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(|x| sanitizar(x, chave_pai)).collect()),
        Value::String(s) if s.chars().count() > 500 => {
            json!({ "__redacted_large_string__": true, "length": s.chars().count(), "sha256": sha_hex(s.as_bytes()) })
        }
        outro => outro.clone(),
    }
}

fn agora_ms() -> String {
    chrono::Local::now()
        .format("%Y-%m-%dT%H:%M:%S%.3f")
        .to_string()
}

fn agora_s() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// Avisos do IBS/CBS de um serviço que leva o grupo IBSCBS: código fora da tabela escolhida
/// para o ambiente (vigente na competência `data`, AAAA-MM-DD) e combinação que o Anexo VIII
/// não prevê. Não bloqueiam: as tabelas mudam por data e versão, e a SEFIN é quem decide.
pub fn avisos_tributacao(form: &cadastro::ServicoForm, rtc_exigido: bool, ambiente: &str, data: &str) -> Vec<String> {
    let trib = crate::texto::only_digits(&form.cTribNac);
    if !(rtc_exigido || form.tem_rtc() || crate::leiaute::so_no_novo(&trib)) {
        return Vec::new();
    }
    let mut avisos = crate::catalogo::avisos_tabelas(ambiente, data, &form.rtc_cIndOp, &form.rtc_CST, &form.rtc_cClassTrib);
    avisos.extend(crate::catalogo::avisos_correlacao(
        ambiente,
        data,
        &trib,
        &form.cNBS,
        &form.rtc_cIndOp,
        &form.rtc_cClassTrib,
    ));
    avisos
}

struct Registro {
    caminho: PathBuf,
    iniciado: String,
    eventos: Vec<Value>,
    resultado: Option<Value>,
}

impl Registro {
    fn novo() -> Registro {
        let pasta = registro::pasta_logs().join("emissoes");
        let _ = std::fs::create_dir_all(&pasta);
        // melhor esforço: apaga os registros velhos
        if let Ok(itens) = std::fs::read_dir(&pasta) {
            let limite = std::time::Duration::from_secs(RETENCAO_DIAS * 86400);
            for e in itens.flatten() {
                let velho = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|i| i > limite);
                if velho && e.file_name().to_string_lossy().ends_with("_workflow.json") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let nome = format!(
            "{}_workflow.json",
            chrono::Local::now().format("%Y%m%d_%H%M%S_%6f")
        );
        Registro {
            caminho: pasta.join(nome),
            iniciado: agora_ms(),
            eventos: Vec::new(),
            resultado: None,
        }
    }

    fn caminho(&self) -> String {
        self.caminho.to_string_lossy().into_owned()
    }

    fn evento(&mut self, etapa: &str, mensagem: &str, dados: Value) {
        self.eventos.push(json!({ "ts": agora_ms(), "stage": etapa, "message": mensagem, "data": sanitizar(&dados, "") }));
        self.gravar(None, None);
    }

    /// Melhor esforço: o registro é caixa-preta, nunca pode derrubar uma emissão que a SEFIN já
    /// aceitou (disco cheio, antivírus segurando o arquivo…).
    fn gravar(&self, sucesso: Option<bool>, erro: Option<Value>) {
        let mut carga = Map::new();
        carga.insert("started_at".into(), json!(self.iniciado));
        carga.insert("updated_at".into(), json!(agora_ms()));
        carga.insert("success".into(), json!(sucesso));
        carga.insert("events".into(), Value::Array(self.eventos.clone()));
        if let Some(e) = erro {
            carga.insert("error".into(), sanitizar(&e, ""));
        }
        if let Some(r) = &self.resultado {
            carga.insert("final_result".into(), sanitizar(r, ""));
        }
        let texto = jsonpy::dumps(
            &Value::Object(carga),
            jsonpy::Formato {
                ordenar: false,
                recuo: Some(2),
                compacto: false,
                so_ascii: false,
            },
        );
        let _ = std::fs::write(&self.caminho, texto);
    }

    fn falhou(&self, e: &Erro) {
        let mut erro = json!({ "type": e.tipo, "message": e.msg, "traceback": "" });
        if let Some(bloqueio) = e.dado("bloqueio").as_str() {
            erro["bloqueio"] = json!(bloqueio);
        }
        self.gravar(
            Some(false),
            Some(erro),
        );
    }

    fn anexar_ao_erro(&self, mut erro: Erro, tipo_original: &str) -> Erro {
        let dados = erro.dados.get_or_insert_with(|| Box::new(json!({})));
        if let Some(dados) = dados.as_object_mut() {
            // O cliente remoto recebe apenas a referência e a sequência de etapas.
            // Os dados dos eventos contêm informações de cadastro e caminhos locais.
            let etapas: Vec<Value> = self.eventos.iter()
                .map(|evento| json!({ "horario": evento["ts"], "etapa": evento["stage"] }))
                .collect();
            dados.insert("log_path".into(), json!(self.caminho()));
            dados.insert("log_emissao".into(), json!({
                "arquivo": self.caminho.file_name().and_then(|nome| nome.to_str()),
                "inicio": self.iniciado,
                "erro": tipo_original,
                "etapas": etapas,
            }));
        }
        erro
    }
}

// --------------------------------------------------------------------------------------------- //
// Config final, pré-visualização
// --------------------------------------------------------------------------------------------- //
/// Os namespaces do XML (endpoints.ini [xml]): (NFS-e, assinatura digital).
pub fn namespaces() -> Res<(String, String)> {
    let cfg = Ini::de_arquivo(
        &caminhos::recurso(&["configs"]).join("endpoints.ini"),
        false,
    )?;
    let ou = |v: String, padrao: &str| if v.is_empty() { padrao.to_string() } else { v };
    Ok((
        ou(cfg.val("xml", "nfse_ns", ""), validacao::NS_NFSE),
        ou(cfg.val("xml", "xmldsig_ns", ""), validacao::NS_DS),
    ))
}

fn forcado<'a>(lista: &'a Forcados, secao: &str, opcao: &str) -> Option<&'a str> {
    lista
        .iter()
        .find(|((s, o), _)| s == secao && o == opcao)
        .map(|(_, v)| v.as_str())
}

/// Ambiente e série primeiro; depois o que quem chama forçou.
fn forcados_da_emissao(prestador: &str, ambiente: &str, extra: &Forcados) -> Res<Forcados> {
    let mut f: Forcados = Vec::new();
    config_dps::forcar(&mut f, "dps", "tpAmb", ambiente);
    config_dps::forcar(
        &mut f,
        "dps",
        "serie",
        &cadastro::get_serie(prestador, ambiente)?,
    );
    for ((secao, opcao), valor) in extra {
        config_dps::forcar(&mut f, secao, opcao, valor);
    }
    Ok(f)
}

/// A config final de uma emissão: (o texto dela, como é guardado; a config como a emissão a lê).
fn config_final_e_texto(
    prestador: &str,
    tomador: &str,
    servico: &str,
    form: Option<&ServicoForm>,
    ambiente: &str,
    extra: &Forcados,
) -> Res<(String, Ini)> {
    let mut forcados = forcados_da_emissao(prestador, ambiente, extra)?;
    // Um número devolvido (DPS que a SEFIN não processou) é usado antes do próximo do contador.
    if forcado(&forcados, "dps", "nDPS").is_none()
        && let Some(amb) = forcado(&forcados, "dps", "tpAmb").map(str::to_owned)
        && let Some(serie) = forcado(&forcados, "dps", "serie").and_then(|s| cadastro::numero_da_serie(s).ok())
        && let Some(numero) = cadastro::menor_dps_livre_em(&banco::conn()?, prestador, &amb, serie)?
    {
        config_dps::forcar(&mut forcados, "dps", "nDPS", &numero.to_string());
    }
    let last_dps = cadastro::ensure_last_dps(prestador, ambiente)?;
    let tributos = cadastro::config_tributos_file(prestador);
    let ativa = cadastro::compose_active_config(prestador, tomador, servico, form)?;
    let ctx = Contexto {
        last_dps: &last_dps,
        tributos: &tributos,
    };
    let mut limpa = config_dps::parse_configs(
        &cadastro::config_prestador_file(prestador),
        &ativa,
        &ctx,
        &forcados,
    )?;
    crate::vencimento::aplicar(&mut limpa)?;
    crate::redutor_social::aplicar(&mut limpa, prestador, ambiente)?;
    crate::leiaute::completar_locacao(&mut limpa)?;
    let texto = limpa.para_texto();
    Ok((texto, limpa.ida_e_volta(true)?))
}

/// As DPS do prestador que esperam na fila de transmissão (ou num lote): o redutor social delas
/// já está reservado.
pub(crate) fn dps_na_fila(prestador: &str) -> Res<Vec<Vec<u8>>> {
    let con = banco::conn()?;
    let mut st = con.prepare(
        "SELECT xml FROM pendente WHERE prestador=?1 AND situacao IN ('fila','lote')",
    )?;
    let linhas = st
        .query_map(params![prestador], |r| r.get::<_, Vec<u8>>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(linhas.into_iter().filter(|x| crate::redutor_social::tem_redutor(x)).collect())
}

/// A config final de uma emissão, como a emissão a lê (depois de passar por arquivo).
pub fn config_final(
    prestador: &str,
    tomador: &str,
    servico: &str,
    form: Option<&ServicoForm>,
    ambiente: &str,
    extra: &Forcados,
) -> Res<Ini> {
    Ok(config_final_e_texto(prestador, tomador, servico, form, ambiente, extra)?.1)
}

/// Como uma seção aparece na pré-visualização: o último nome dela; nos grupos que se repetem
/// (unidades do imóvel, bens móveis…), a partir do grupo numerado: `gUnidImob[1].end`.
fn rotulo_da_secao(secao: &str) -> String {
    let partes: Vec<&str> = secao.split('.').collect();
    let numero = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    match partes.iter().position(|p| numero(p)) {
        Some(i) if i > 0 => {
            let mut rotulo = String::new();
            for (k, parte) in partes[i - 1..].iter().enumerate() {
                if numero(parte) {
                    rotulo.push_str(&format!("[{parte}]"));
                } else {
                    if k > 0 {
                        rotulo.push('.');
                    }
                    rotulo.push_str(parte);
                }
            }
            rotulo
        }
        _ => partes.last().copied().unwrap_or(secao).to_string(),
    }
}

/// Resolve {auto}, monta a DPS e valida contra o XSD — sem rede, sem assinatura. Não altera a
/// numeração nem guarda nada. Com `form`, usa o serviço EM MEMÓRIA (nada é salvo no cadastro só
/// por pré-visualizar). `extra` entra na config final (ex.: grupo <subst> de uma substituição).
pub fn preview_emissao(
    prestador: &str,
    tomador: &str,
    ambiente: &str,
    servico: &str,
    form: Option<&ServicoForm>,
    extra: &Forcados,
) -> Res<Value> {
    preview_emissao_com(prestador, tomador, ambiente, servico, form, extra, false)
}

/// [preview_emissao], podendo também ASSINAR a DPS com o certificado que a emissão usaria
/// (o próprio ou o procurador escolhido no serviço) — só para mostrar e baixar o XML assinado:
/// nada é enviado nem guardado, e a numeração não anda. A emissão monta e assina de novo (com a
/// data/hora do envio).
pub fn preview_emissao_com(
    prestador: &str,
    tomador: &str,
    ambiente: &str,
    servico: &str,
    form: Option<&ServicoForm>,
    extra: &Forcados,
    assinar: bool,
) -> Res<Value> {
    if cadastro::ambiente_rotulo(ambiente).is_none() {
        return Err(Erro::valor(format!(
            "Ambiente inválido: {}.",
            pyfmt::repr(ambiente)
        )));
    }
    let do_cadastro;
    let form = match form {
        Some(f) => f,
        None => {
            do_cadastro = cadastro::get_servico(prestador, tomador, servico)?;
            &do_cadastro
        }
    };
    let (extra_normalizado, _) = normalizar_data_emissao(extra)?;
    let extra = &extra_normalizado;
    let competencia = competencia_validada(extra)?;
    let rtc_exigido = cadastro::rtc_required(prestador, form, ambiente, competencia)?;
    let mut erros = form.validate(rtc_exigido);
    erros.extend(form.problemas_com_o_prestador(prestador));
    if !erros.is_empty() {
        return Err(Erro::valor(format!(
            "Serviço inválido para pré-visualização:\n- {}",
            erros.join("\n- ")
        )));
    }
    let (ns_nfse, ns_ds) = namespaces()?;
    let cfg = config_final(prestador, tomador, servico, Some(form), ambiente, extra)?;
    let montada = dps_xml::montar(&cfg, &ns_nfse)?;
    validacao::validar_dps(&montada.xml)?;
    let varredura = validacao::seguranca_basica(&montada.xml, &ns_nfse, &ns_ds, true)?;

    let mut valores = Map::new();
    for secao in cfg.secoes() {
        if secao.starts_with("valores") || secao.starts_with("IBSCBS") {
            let rotulo = rotulo_da_secao(secao);
            for (k, v) in cfg.itens(secao) {
                valores.insert(format!("{rotulo}.{k}"), Value::String(v.to_string()));
            }
        }
    }
    let mut r = json!({
        "id_dps": montada.id_dps,
        "n_dps": montada.n_dps,
        "serie": montada.serie,
        "tp_amb": ambiente,
        "valores": valores,
        "resumo": crate::resumo_dps::resumo(&montada.xml)?,
        "xml": String::from_utf8_lossy(&montada.bonito),
        "validation_issues": varredura.get("issues_count").cloned().unwrap_or(json!(0)),
        // O que perguntar ao ADN sobre a alíquota do município (a tela consulta depois, sem
        // segurar a prévia). O certificado é o que a emissão usaria.
        "aliquota_consulta": crate::parametros_municipais::consulta_da_dps(
            &montada.xml,
            &cadastro::cert_da_emissao(prestador, form).unwrap_or_default(),
        ),
        // O que falta para estimar o IBS e a CBS (a tela pede depois, com o ISSQN do município).
        "ibs_cbs": crate::ibs_cbs::consulta_da_dps(&montada.xml, ambiente),
        "avisos_tributacao": avisos_tributacao(
            form,
            rtc_exigido,
            ambiente,
            &competencia.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
        ),
    });
    if let Some(aviso) = config_dps::aviso_da_retencao_digitada(&cfg)
        && let Some(avisos) = r["avisos_tributacao"].as_array_mut()
    {
        avisos.push(json!(aviso));
    }
    if assinar {
        let cert = cadastro::cert_da_emissao(prestador, form)?;
        if aparar(&cert).is_empty() {
            return Err(Erro::valor(SEM_CERTIFICADO));
        }
        let material = cadastro::material_do_prestador(prestador, Some(&cert))?
            .ok_or_else(|| Erro::valor(SEM_CERTIFICADO))?;
        let validade = crate::certificado::titular(&material.cert_der)?;
        let agora = chrono::Utc::now().timestamp();
        if !(validade.de..=validade.ate).contains(&agora) {
            return Err(Erro::valor("O certificado está fora do período de validade."));
        }
        let (assinado, _) = assinatura::assinar_dps(&montada.xml, &ns_nfse, &material)?;
        let bonito = xml::para_bytes_bonito(&xml::ler(&assinado)?);
        r["cert"] = json!(cert);
        r["xml_assinado"] = json!(String::from_utf8_lossy(&bonito));
        r["xml_assinado_bruto"] = json!(String::from_utf8_lossy(&assinado));
    }
    Ok(r)
}

/// O que só a SEFIN calcula e muda quanto o cliente paga pela nota, estimado antes de emitir, para o
/// Vincular pagamento: o ISSQN retido (com a alíquota do município) e, com competência a partir de
/// 01/03/2027, a CBS e o IBS, que somam ao líquido. Nada é gravado e a numeração não anda.
///
/// `iss_retido` (centavos) é nulo quando não há retenção ou o município não informou a alíquota.
/// Com `estimado`, `centavos` é o total a receber (com o ISSQN retido já descontado) e `ibs_cbs`, a parte
/// do imposto; sem ele, `motivo` diz por que o IBS e a CBS ficaram de fora.
pub fn total_estimado(
    prestador: &str,
    tomador: &str,
    ambiente: &str,
    servico: &str,
    form: &ServicoForm,
    extra: &Forcados,
) -> Res<Value> {
    if cadastro::ambiente_rotulo(ambiente).is_none() {
        return Err(Erro::valor("Ambiente inválido."));
    }
    let (extra, _) = normalizar_data_emissao(extra)?;
    let (ns_nfse, _) = namespaces()?;
    let cfg = config_final(prestador, tomador, servico, Some(form), ambiente, &extra)?;
    let xml = dps_xml::montar(&cfg, &ns_nfse)?.xml;
    let raiz = xml::ler(&xml)?;
    let elementos = raiz.todos();
    let campo = |nome: &str| {
        elementos.iter().find(|e| e.nome == nome).map_or("", |e| e.texto_inicial().trim()).to_string()
    };
    let retido = matches!(campo("tpRetISSQN").as_str(), "2" | "3");
    let por_fora = crate::reforma::sem_pis_cofins(&campo("dCompet"));
    let consulta = crate::ibs_cbs::consulta_da_dps(&xml, ambiente);
    let com_ibs_cbs = por_fora && consulta["estimar"] == json!(true);
    let centavos = |v: &Value| {
        v.as_str()
            .and_then(|s| s.parse::<rust_decimal::Decimal>().ok())
            .and_then(|d| (d * rust_decimal::Decimal::ONE_HUNDRED).round().to_string().parse::<i64>().ok())
            .unwrap_or(0)
    };
    // O ISSQN também sai da base do IBS/CBS: sem a alíquota do município, a estimativa segue sem ele.
    let issqn = if retido || (com_ibs_cbs && consulta["iss"] == json!(true)) {
        let pergunta = crate::parametros_municipais::consulta_da_dps(
            &xml,
            &cadastro::cert_da_emissao(prestador, form).unwrap_or_default(),
        );
        crate::parametros_municipais::aliquota(prestador, ambiente, &pergunta, None)
            .ok()
            .and_then(|r| r["issqn"].as_str().map(str::to_owned))
    } else {
        None
    };
    let iss_retido = issqn.as_ref().filter(|_| retido).map(|v| centavos(&json!(v)));
    let sem_ibs_cbs = |motivo: &Value| {
        if retido {
            registro::info("emissao", &format!(
                "ISSQN retido estimado para o valor a receber: {}.",
                iss_retido.map_or("sem a alíquota do município".into(), crate::pagamentos::reais)
            ));
        }
        json!({
            "estimado": false, "motivo": motivo, "sem_grupo": consulta["sem_grupo"],
            "iss_retido": iss_retido,
        })
    };
    if !com_ibs_cbs {
        return Ok(sem_ibs_cbs(if por_fora { &consulta["motivo"] } else { &Value::Null }));
    }
    let r = crate::ibs_cbs::estimar(&consulta, issqn.as_deref(), None)?;
    if r["estimada"] != json!(true) {
        return Ok(sem_ibs_cbs(&r["motivo"]));
    }
    registro::info(
        "emissao",
        &format!(
            "Valor a receber estimado: {} (IBS e CBS: {}).",
            r["nota_texto"].as_str().unwrap_or(""),
            r["total_texto"].as_str().unwrap_or("")
        ),
    );
    Ok(json!({
        "estimado": true,
        "por_fora": r["por_fora"],
        "centavos": centavos(&r["nota"]),
        "ibs_cbs": if r["por_fora"] == json!(true) { centavos(&r["total"]) } else { 0 },
        "iss_descontado": r["iss_descontado"],
        "iss_retido": iss_retido,
    }))
}

// --------------------------------------------------------------------------------------------- //
// SEFIN Nacional
// --------------------------------------------------------------------------------------------- //
/// Os endereços da SEFIN do ambiente em endpoints.ini [ambiente_N]: `sefin_base_url` (o de sempre)
/// e, quando existe, `sefin_base_url_nt009` (o do leiaute novo).
fn enderecos_sefin(tp_amb: &str) -> Res<(String, Option<String>)> {
    let caminho = caminhos::recurso(&["configs"]).join("endpoints.ini");
    if !caminho.is_file() {
        return Err(Erro::nao_encontrado(format!(
            "Não foi possível ler endpoints.ini: {}",
            caminho.display()
        )));
    }
    let ini = Ini::de_arquivo(&caminho, false)?;
    let secao = format!("ambiente_{tp_amb}");
    if !ini.tem_secao(&secao) {
        return Err(Erro::valor(format!(
            "Endpoint ausente em endpoints.ini: [{secao}]"
        )));
    }
    let ler = |campo: &str| ini.val(&secao, campo, "").trim().trim_end_matches('/').to_string();
    let base = ler("sefin_base_url");
    if base.is_empty() {
        return Err(Erro::valor(format!(
            "Campo obrigatório vazio em endpoints.ini: [{secao}] sefin_base_url"
        )));
    }
    let novo = Some(ler("sefin_base_url_nt009")).filter(|b| !b.is_empty());
    Ok((base, novo))
}

/// Por onde falar com a SEFIN sobre uma nota: (endereço, leiaute novo). `nota_nova` é o leiaute
/// da DPS da nota (None: desconhecido, vale o que a SEFIN aceita no ambiente).
///
/// Com `sefin_base_url_nt009` (produção, desde 08/12/2026) os dois leiautes têm endereços
/// paralelos: a nota no leiaute novo vai ao endereço dele (v2, só 1.02) e a nota no leiaute em
/// vigor continua no de sempre (só 1.01), cada uma com eventos na própria versão. Sem ele
/// (homologação) há um endereço só, que recebe o leiaute que a SEFIN aceita no ambiente.
pub fn rota_sefin(tp_amb: &str, nota_nova: Option<bool>) -> Res<(String, bool)> {
    let (base, base_nova) = enderecos_sefin(tp_amb)?;
    let aceito = crate::leiaute::aceito_pela_sefin(tp_amb);
    Ok(match base_nova {
        Some(nova) if nota_nova.unwrap_or(aceito) => (nova, true),
        Some(_) => (base, false),
        None => (base, aceito),
    })
}

/// Os endereços onde procurar uma nota de leiaute desconhecido: primeiro o mais provável. Com
/// endereços paralelos, o outro entra em seguida (só para consultas, que não mudam nada).
pub fn rotas_de_consulta(tp_amb: &str, nota_nova: Option<bool>) -> Res<Vec<String>> {
    let (primeira, novo) = rota_sefin(tp_amb, nota_nova)?;
    let mut rotas = vec![primeira];
    if nota_nova.is_none() {
        let (outra, _) = rota_sefin(tp_amb, Some(!novo))?;
        if !rotas.contains(&outra) {
            rotas.push(outra);
        }
    }
    Ok(rotas)
}

pub fn gzip_b64(dados: &[u8]) -> String {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(9));
    let _ = z.write_all(dados);
    STANDARD.encode(z.finish().unwrap_or_default())
}

/// base64 + gzip -> bytes (erro com a mensagem de quem leu).
pub fn b64_gunzip(texto: &str) -> Result<Vec<u8>, String> {
    let bruto = STANDARD
        .decode(texto.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(bruto.as_slice())
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// O ambiente (tpAmb) escrito dentro de um XML.
fn tp_amb_do_xml(xml_bytes: &[u8]) -> Res<String> {
    let raiz = xml::ler(xml_bytes)?;
    raiz.todos()
        .into_iter()
        .find(|e| e.nome == "tpAmb" && !e.texto_inicial().is_empty())
        .map(|e| aparar(e.texto_inicial()).to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Erro::valor("tpAmb não encontrado no XML dentro do payload."))
}

/// A resposta 2xx?
fn sucesso(registro: &Value) -> bool {
    registro
        .get("status_code")
        .and_then(Value::as_i64)
        .is_some_and(|s| (200..300).contains(&s))
}

/// Procura (em qualquer nível) o primeiro valor não vazio de uma destas chaves.
pub fn achar_valor<'a>(v: &'a Value, chaves: &[&str]) -> Option<&'a Value> {
    let vazio = |x: &Value| x.is_null() || x.as_str() == Some("");
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if chaves.iter().any(|c| c.eq_ignore_ascii_case(k)) && !vazio(x) {
                    return Some(x);
                }
            }
            m.values()
                .filter_map(|x| achar_valor(x, chaves))
                .find(|x| !vazio(x))
        }
        Value::Array(a) => a
            .iter()
            .filter_map(|x| achar_valor(x, chaves))
            .find(|x| !vazio(x)),
        _ => None,
    }
}

const CHAVES_DA_CHAVE: [&str; 3] = ["chaveAcesso", "chave_acesso", "chave"];

fn texto_py(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        outro => jsonpy::dumps(outro, jsonpy::Formato::UTF8),
    }
}

fn chave_da_resposta(corpo: &Value) -> String {
    achar_valor(corpo, &CHAVES_DA_CHAVE)
        .map(texto_py)
        .unwrap_or_default()
}

/// Coleta os códigos de erro ('Codigo') do corpo de resposta da SEFIN (qualquer nível).
pub fn codigos_erro(corpo: &Value) -> Vec<String> {
    fn andar(v: &Value, achados: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    match x {
                        Value::String(s) if k.to_lowercase() == "codigo" => {
                            achados.push(aparar(s).to_uppercase())
                        }
                        outro => andar(outro, achados),
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| andar(x, achados)),
            _ => {}
        }
    }
    let mut achados = Vec::new();
    andar(corpo, &mut achados);
    achados
}

/// Resumo curto do corpo de erro da SEFIN para exibir ao usuário: "código - descrição
/// (detalhe)" de cada erro, sem o JSON cru (que traz o idDPS com o CNPJ e barras de escape).
/// Sem erros estruturados, cai no texto do corpo.
pub fn resumo_do_corpo(corpo: &Value) -> String {
    let erros = erros_da_sefin(corpo);
    if !erros.is_empty() {
        return erros.join("; ").chars().take(900).collect();
    }
    resumo_cru(corpo)
}

/// Os itens com "Codigo" e "Descricao" (em qualquer nível e caixa) do corpo da SEFIN.
fn erros_da_sefin(corpo: &Value) -> Vec<String> {
    fn campo<'a>(m: &'a Map<String, Value>, nome: &str) -> Option<&'a Value> {
        m.iter().find(|(k, _)| k.eq_ignore_ascii_case(nome)).map(|(_, v)| v)
    }
    fn andar(v: &Value, achados: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                let cod = campo(m, "Codigo").map(texto_py).unwrap_or_default();
                let desc = campo(m, "Descricao").map(texto_py).unwrap_or_default();
                if !aparar(&cod).is_empty() || !aparar(&desc).is_empty() {
                    let mut linha = [aparar(&cod), aparar(&desc)]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" - ");
                    let compl = campo(m, "Complemento").map(texto_py).unwrap_or_default();
                    let detalhe = detalhe_legivel(&compl);
                    if !detalhe.is_empty() {
                        linha = format!("{} ({detalhe})", linha.trim_end_matches('.'));
                    }
                    if revogacao_nao_conferida(&compl) {
                        linha.push_str(
                            ". A SEFIN não conseguiu consultar a revogação da cadeia do certificado; \
                             costuma ser passageiro: tente de novo mais tarde.",
                        );
                    }
                    achados.push(linha);
                    return;
                }
                m.values().for_each(|x| andar(x, achados));
            }
            Value::Array(a) => a.iter().for_each(|x| andar(x, achados)),
            _ => {}
        }
    }
    let mut achados = Vec::new();
    andar(corpo, &mut achados);
    achados
}

/// O "Complemento" da SEFIN às vezes é outro JSON dentro de um texto: tira escapes, chaves e
/// aspas e junta os valores, sem repetir.
fn detalhe_legivel(complemento: &str) -> String {
    let t = aparar(complemento);
    if t.is_empty() {
        return String::new();
    }
    let mut partes: Vec<String> = Vec::new();
    fn juntar(v: &Value, partes: &mut Vec<String>) {
        match v {
            Value::Object(m) => m.values().for_each(|x| juntar(x, partes)),
            Value::Array(a) => a.iter().for_each(|x| juntar(x, partes)),
            // Um texto que é outro JSON (a SEFIN manda a cadeia do certificado assim).
            Value::String(s)
                if matches!(aparar(s).chars().next(), Some('{' | '['))
                    && serde_json::from_str::<Value>(aparar(s)).is_ok_and(|x| x.is_object() || x.is_array()) =>
            {
                if let Ok(x) = serde_json::from_str::<Value>(aparar(s)) {
                    juntar(&x, partes);
                }
            }
            outro => {
                let s = texto_py(outro).split_whitespace().collect::<Vec<_>>().join(" ");
                if !s.is_empty() && !partes.contains(&s) {
                    partes.push(s);
                }
            }
        }
    }
    match serde_json::from_str::<Value>(t) {
        Ok(v) if v.is_object() || v.is_array() => juntar(&v, &mut partes),
        _ => {
            let limpo: String = t
                .replace("\\r", " ")
                .replace("\\n", " ")
                .chars()
                .filter(|c| !matches!(c, '\\' | '{' | '}' | '[' | ']' | '"'))
                .collect();
            partes.push(limpo.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    let junto = partes.join("; ");
    if junto.chars().count() > 300 {
        format!("{}…", junto.chars().take(300).collect::<String>().trim_end())
    } else {
        junto
    }
}

fn revogacao_nao_conferida(complemento: &str) -> bool {
    let t = complemento.to_lowercase();
    t.contains("revocationstatusunknown") || t.contains("unable to check revocation")
}

fn resumo_cru(corpo: &Value) -> String {
    let s = match corpo {
        Value::Object(_) | Value::Array(_) => jsonpy::dumps(corpo, jsonpy::Formato::UTF8),
        outro => texto_py(outro),
    };
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(600)
        .collect()
}

/// O XML que veio numa resposta de download.
fn xml_da_resposta(corpo: &Value) -> Res<Vec<u8>> {
    match corpo {
        Value::String(s) => {
            let t = aparar(s);
            if t.starts_with('<') {
                return Ok(t.as_bytes().to_vec());
            }
        }
        Value::Object(m) => {
            for chave in ["nfseXmlGZipB64", "nfse_xml_gzip_b64"] {
                if let Some(v) = m
                    .get(chave)
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
                {
                    return b64_gunzip(&texto_py(v)).map_err(|e| {
                        Erro::valor(format!(
                            "Campo {chave} inválido no retorno do download: {e}"
                        ))
                    });
                }
            }
            for chave in ["nfseXml", "nfse_xml", "xml"] {
                if let Some(v) = m
                    .get(chave)
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
                {
                    let t = texto_py(v);
                    let t = aparar(&t);
                    if t.starts_with('<') {
                        return Ok(t.as_bytes().to_vec());
                    }
                }
            }
        }
        _ => {}
    }
    Err(Erro::valor("Retorno do download não contém XML."))
}

fn conferir_xml_substituta(
    raiz: &xml::Elemento,
    chave: &str,
    ambiente: &str,
    id_dps: &str,
    antiga: &str,
) -> Res<()> {
    let nota = raiz.achar("infNFSe");
    let dps = nota.and_then(|n| n.achar_caminho(&["DPS", "infDPS"]));
    let id_nota = nota.and_then(|n| n.attr("Id")).unwrap_or_default();
    let campo = |caminho: &[&str]| {
        dps.and_then(|d| d.achar_caminho(caminho))
            .map(|e| aparar(e.texto_inicial()))
            .unwrap_or_default()
    };
    if raiz.nome != "NFSe"
        || only_chave(id_nota.strip_prefix("NFS").unwrap_or(id_nota)) != chave
        || dps.and_then(|d| d.attr("Id")) != Some(id_dps)
        || campo(&["tpAmb"]) != ambiente
        || campo(&["subst", "chSubstda"]) != antiga
    {
        return Err(Erro::valor("O XML baixado não confirma esta substituição. A DPS continua na fila para conferência."));
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------- //
// Uma emissão em andamento
// --------------------------------------------------------------------------------------------- //
struct Andamento {
    prestador: String,
    /// Nome do certificado em uso (ver `cadastro::list_certificados`).
    cert: String,
    cfg: Ini,
    config_texto: String,
    material: Material,
    sessao: Option<Sessao>,
    last_dps: String,
    ns_nfse: String,
    ns_ds: String,
    registro: Registro,
    numero_atual: Option<String>,
    operacao: Option<Operacao>,
    /// A SEFIN rejeitou com E0014 (DPS já processada) e a chave foi recuperada por GET /dps: a
    /// nota NÃO foi gerada agora, veio de um envio anterior. A tela precisa avisar.
    recuperada_e0014: bool,
}

impl Andamento {
    /// A conexão com a SEFIN, uma por operação (POST /nfse e os GETs batem no mesmo host).
    fn sessao(&mut self) -> Res<&Sessao> {
        if self.sessao.is_none() {
            self.sessao = Some(Sessao::nova(
                Some(&self.material),
                Tempo::igual(TEMPO_SEFIN),
                IDENTIFICACAO,
                false,
            )?);
        }
        Ok(self.sessao.as_ref().expect("sessão criada"))
    }

    fn tp_amb(&self) -> Res<String> {
        let v = self.cfg.val("dps", "tpAmb", "");
        if v.is_empty() {
            return Err(Erro::valor(
                "tpAmb ausente na config final; não é possível determinar o ambiente de download.",
            ));
        }
        Ok(v)
    }

    fn pendencia(
        &self,
        n_dps: &str,
        serie: &str,
        id_dps: &str,
        assinado: &[u8],
        status: Option<i64>,
        chave: &str,
    ) -> Pendencia {
        Pendencia {
            n_dps: n_dps.to_string(),
            serie: serie.to_string(),
            id_dps: id_dps.to_string(),
            tp_amb: self.tp_amb().unwrap_or_default(),
            signed_xml: STANDARD.encode(assinado),
            shadow_config: self.config_texto.clone(),
            status_code: status,
            log_path: Some(self.registro.caminho()),
            chave: chave.to_string(),
            mensagem: String::new(),
            cert: self.cert.clone(),
            nunca_chegou: false,
        }
    }

    fn enviar(&mut self, payload_b64: &str, xml_assinado: &[u8]) -> Res<Value> {
        self.registro
            .evento("send", "enviando payload para sefin_sender", json!({}));
        let (base, _) = rota_sefin(
            &tp_amb_do_xml(xml_assinado)?,
            crate::leiaute::dps_no_novo(xml_assinado),
        )?;
        let url = format!("{base}/nfse");
        let resposta = self.sessao()?.post_json(
            &url,
            &json!({ "dpsXmlGZipB64": payload_b64 }),
            &[("Content-Type", "application/json")],
        )?;
        let r = resposta.registro();
        self.registro.evento(
            "send",
            "retorno recebido da SEFIN",
            json!({ "response_path": "", "status_code": r.get("status_code"), "reason": r.get("reason") }),
        );
        Ok(r)
    }

    /// Falhas de rede, HTTP 408/429 e respostas 5xx preservam a DPS para reenviar; a pendência
    /// diz se a SEFIN certamente não processou o envio (`nunca_chegou`). As demais respostas 4xx
    /// são recusas deste envio.
    fn enviar_ou_classificar(
        &mut self,
        payload_b64: &str,
        n_dps: &str,
        serie: &str,
        id_dps: &str,
        assinado: &[u8],
    ) -> Res<Value> {
        let resposta = match self.enviar(payload_b64, assinado) {
            Ok(r) => r,
            Err(e) if rede::erro_de_rede(&e) => {
                let msg = format!("Sem conexão com a SEFIN: {e}");
                let nao_saiu = rede::pedido_nao_enviado(&e);
                self.registro.evento(
                    "send",
                    "transmissão indisponível — DPS elegível para fila",
                    json!({ "error": msg, "pedido_enviado": !nao_saiu }),
                );
                let mut pendencia = self.pendencia(n_dps, serie, id_dps, assinado, None, "");
                pendencia.nunca_chegou = nao_saiu;
                return Err(pendente(msg, pendencia));
            }
            Err(e) => return Err(e),
        };
        if sucesso(&resposta) {
            return Ok(resposta);
        }
        let status = resposta.get("status_code").and_then(Value::as_i64);
        let status_txt = status
            .map(|s| s.to_string())
            .unwrap_or_else(|| "None".into());
        if status.is_none_or(|s| s == 408 || s == 429 || s >= 500) {
            let msg = if status == Some(429) {
                "A SEFIN limitou as requisições (HTTP 429). Aguarde e tente novamente.".into()
            } else {
                format!("SEFIN indisponível (HTTP {status_txt}).")
            };
            self.registro.evento(
                "send",
                "transmissão indisponível — DPS elegível para fila",
                json!({ "error": msg }),
            );
            let mut pendencia = self.pendencia(n_dps, serie, id_dps, assinado, status, "");
            // 408 e 429: a SEFIN avisou que não processou. 5xx: pode ter processado.
            pendencia.nunca_chegou = matches!(status, Some(408 | 429));
            return Err(pendente(msg, pendencia));
        }
        let corpo = resposta.get("body").cloned().unwrap_or(Value::Null);
        let mensagem = if status == Some(403) {
            "A SEFIN recusou o acesso ao envio (HTTP 403). Confira o certificado e o endereço da SEFIN para este ambiente.".to_string()
        } else {
            format!(
                "Emissão REJEITADA pela SEFIN (HTTP {status_txt}): {}",
                resumo_do_corpo(&corpo)
            )
        };
        Err(rejeitada(mensagem, status, &corpo))
    }

    /// Envia a DPS recém-reservada. Na E0014 (esta DPS — CNPJ+série+nDPS — já virou NFS-e num
    /// envio anterior, ex.: o contador local ficou atrás da SEFIN) recupera a chave pelo idDps e
    /// segue para o download, SEM retransmitir: sem isso a emissão travaria nesse número.
    fn enviar_recuperando_e0014(
        &mut self, payload_b64: &str, montada: &dps_xml::Montada, assinado: &[u8],
    ) -> Res<Value> {
        let e = match self.enviar_ou_classificar(
            payload_b64, &montada.n_dps, &montada.serie, &montada.id_dps, assinado,
        ) {
            Ok(r) => return Ok(r),
            Err(e) => e,
        };
        if e.tipo != "EmissionRejected" || !codigos_erro(e.dado("body")).iter().any(|c| c == "E0014") {
            return Err(e);
        }
        let tp_amb = self.tp_amb()?;
        let consulta = self.consultar_dps(&montada.id_dps, &tp_amb, crate::leiaute::dps_no_novo(assinado))?;
        let chave_anterior = chave_da_resposta(consulta.get("body").unwrap_or(&Value::Null));
        if chave_anterior.is_empty() {
            return Err(erro_de_emissao(
                format!(
                    "A SEFIN informa que a DPS nº {} JÁ gerou NFS-e (E0014), mas o GET /dps não devolveu a chave \
                     (HTTP {}). Ajuste o próximo número em Configurações > Numeração antes de emitir de novo.",
                    montada.n_dps,
                    consulta.get("status_code").map(texto_py).unwrap_or_else(|| "None".into())
                ),
                Some(&self.registro.caminho()),
                None,
            ));
        }
        self.registro.evento(
            "send",
            "E0014: DPS já processada — chave recuperada por GET /dps",
            json!({ "chaveAcesso": chave_anterior, "nDPS": montada.n_dps }),
        );
        self.recuperada_e0014 = true;
        Ok(json!({ "status_code": 200, "reason": "recuperado-E0014", "body": { "chaveAcesso": chave_anterior } }))
    }

    /// Monta, valida e assina de novo a mesma DPS no leiaute que a SEFIN pediu (`novo`), com o
    /// mesmo número e o mesmo idDps. None quando esta nota não existe no outro leiaute (ex.:
    /// locação, que só existe no novo): a recusa original fica valendo.
    fn remontar_no_leiaute(
        &mut self, anterior: &dps_xml::Montada, novo: bool,
    ) -> Res<Option<(dps_xml::Montada, Vec<u8>)>> {
        let nova = dps_xml::montar(&self.cfg, &self.ns_nfse)?;
        let esperado = if novo { crate::leiaute::Leiaute::Novo } else { crate::leiaute::Leiaute::EmVigor };
        if crate::leiaute::do_xml(&nova.xml) != esperado
            || nova.id_dps != anterior.id_dps
            || nova.n_dps != anterior.n_dps
        {
            return Ok(None);
        }
        validacao::validar_dps(&nova.xml)?;
        validacao::seguranca_basica(&nova.xml, &self.ns_nfse, &self.ns_ds, true)?;
        let (assinada, _) = assinatura::assinar_dps(&nova.xml, &self.ns_nfse, &self.material)?;
        self.registro.evento(
            "sign",
            "DPS montada e assinada de novo no layout pedido pela SEFIN",
            json!({ "idDps": nova.id_dps, "nDPS": nova.n_dps }),
        );
        Ok(Some((nova, assinada)))
    }

    /// GET /dps/{idDps} — devolve a chave de acesso da NFS-e gerada a partir desta DPS (se
    /// existir). Usado para recuperar envios que a SEFIN processou mas cuja resposta se perdeu.
    /// `dps_nova`: o leiaute da DPS enviada (None: procura nos dois endereços, se houver dois).
    fn consultar_dps(&mut self, id_dps: &str, tp_amb: &str, dps_nova: Option<bool>) -> Res<Value> {
        let id_dps = aparar(id_dps);
        // O XML usa "DPS" antes do identificador. O GET da SEFIN recebe só as 42 posições.
        let id_dps = id_dps.strip_prefix("DPS").unwrap_or(id_dps);
        if id_dps.is_empty() {
            return Err(Erro::valor("idDps vazio na consulta de DPS."));
        }
        let mut resposta = Value::Null;
        for base in rotas_de_consulta(tp_amb, dps_nova)? {
            let url = format!("{base}/dps/{id_dps}");
            resposta = self.sessao()?.get(&url, &[])?.registro();
            self.registro.evento("consult_dps", "resposta da consulta à SEFIN",
                json!({"status_code": resposta["status_code"], "url": url}));
            if resposta.get("status_code").and_then(Value::as_i64) != Some(404) {
                break;
            }
        }
        Ok(resposta)
    }

    /// GET /nfse/{chave}: o XML autorizado. (registro da resposta, url, XML)
    fn baixar(&mut self, ambiente: &str, numero: &str, dps_nova: Option<bool>) -> Res<(Value, String, Vec<u8>)> {
        let (ambiente, numero) = (aparar(ambiente), aparar(numero));
        if ambiente.is_empty() {
            return Err(Erro::valor("Ambiente vazio não é permitido."));
        }
        if numero.is_empty() {
            return Err(Erro::valor("Número/chave da NFS-e vazio não é permitido."));
        }
        let (mut r, mut url) = (Value::Null, String::new());
        for base in rotas_de_consulta(ambiente, dps_nova)? {
            url = format!("{base}/nfse/{numero}");
            r = self
                .sessao()?
                .get(
                    &url,
                    &[("Accept", "application/json, application/xml, text/xml, */*")],
                )?
                .registro();
            if r.get("status_code").and_then(Value::as_i64) != Some(404) {
                break;
            }
        }
        if !sucesso(&r) {
            let status = r.get("status_code").and_then(Value::as_i64).unwrap_or(0);
            let motivo = r.get("reason").map(texto_py).unwrap_or_default();
            return Err(Erro::valor(format!(
                "Download do XML falhou: HTTP {status} {motivo} em {url}"
            )));
        }
        let xml_bytes = xml_da_resposta(r.get("body").unwrap_or(&Value::Null))?;
        Ok((r, url, xml_bytes))
    }

    /// Depois do aceite: pega o XML autorizado (o que veio na própria resposta do POST, ou por
    /// GET) e o guarda no banco de notas.
    fn receber_nota(&mut self, corpo: &Value, id_dps: &str, substituida: &str, assinada: Option<&[u8]>) -> Res<Value> {
        // O ambiente de download é o mesmo em que emitimos (tpAmb da DPS), não o que vier no corpo
        // da resposta — nem a 8ª posição da chave, que é o ambiente GERADOR.
        let ambiente = self.tp_amb()?;
        let chave = chave_da_resposta(corpo);
        let chave = aparar(&chave).to_string();
        if chave.is_empty() {
            return Err(Erro::valor(
                "Retorno da transmissão não contém chaveAcesso para baixar o XML transmitido.",
            ));
        }
        // A resposta do POST /nfse JÁ TRAZ a NFS-e autorizada inteira em nfseXmlGZipB64: aproveitar
        // o que já veio poupa uma ida e volta inteira. O GET continua como PLANO B.
        let mut embutido: Option<Vec<u8>> = None;
        if let Some(m) = corpo.as_object() {
            for campo in ["nfseXmlGZipB64", "nfse_xml_gzip_b64"] {
                if let Some(v) = m.get(campo).filter(|v| {
                    !v.is_null() && v.as_str() != Some("") && v.as_bool() != Some(false)
                }) {
                    match b64_gunzip(&texto_py(v)) {
                        Ok(x) => embutido = Some(x),
                        Err(e) => self.registro.evento(
                            "get_nfse",
                            "nfseXmlGZipB64 ilegível — usando o GET",
                            json!({ "error": e }),
                        ),
                    }
                    break;
                }
            }
        }
        let (xml_bytes, baixado) = match embutido {
            Some(x) => {
                self.registro.evento(
                    "get_nfse",
                    "XML da NFS-e veio na resposta do POST (sem GET)",
                    json!({ "tipoAmbiente": ambiente, "number": chave, "bytes": x.len() }),
                );
                (x, None)
            }
            None => {
                self.registro.evento(
                    "get_nfse",
                    "baixando XML da NFS-e",
                    json!({ "tipoAmbiente": ambiente, "number": chave }),
                );
                let (r, url, x) = self.baixar(&ambiente, &chave, assinada.and_then(crate::leiaute::dps_no_novo))?;
                (x, Some((r, url)))
            }
        };
        let raiz = xml::ler(&xml_bytes)?;
        if !substituida.is_empty() {
            conferir_xml_substituta(&raiz, &chave, &ambiente, id_dps, substituida)?;
        } else if let Some(assinada) = assinada {
            let dps = xml::ler(assinada)?;
            let enviada = dps.achar("infDPS").map(xml::canonico);
            let autorizada = raiz.achar_caminho(&["infNFSe", "DPS", "infDPS"]);
            if autorizada.and_then(|d| d.attr("Id")) != Some(id_dps)
                || autorizada.map(xml::canonico) != enviada
            {
                return Err(Erro::novo("DpsDivergente", "O XML recebido não confirma o conteúdo desta DPS. Confira a emissão com a SEFIN."));
            }
        }
        let n_nfse = raiz
            .todos()
            .into_iter()
            .skip(1)
            .find(|e| e.nome == "nNFSe")
            .map(|e| aparar(e.texto_inicial()).to_string())
            .unwrap_or_default();
        if n_nfse.is_empty() {
            return Err(Erro::valor("XML transmitido não contém a tag nNFSe."));
        }
        let oficial = xml::para_bytes(&raiz, true);
        // O XML autorizado vai DIRETO para o banco de notas (origem 'local' = emitida por este
        // programa; é o que a Consulta lista). Chave que já está lá não entra de novo.
        let (_, guardada) = cofre::guardar_emitida(&self.prestador, &oficial)?;
        let resultado = json!({
            "source": if baixado.is_none() { "post_nfse" } else { "download_xml" },
            "chaveAcesso": chave,
            "idDps": id_dps,
            "nNFSe": n_nfse,
            "tipoAmbiente": ambiente,
            "download_request_url": baixado.as_ref().map(|(_, u)| u.as_str()).unwrap_or(""),
            "download_response_path": "",
            "guardada": guardada,
            "official_xml_len": oficial.len(),
            "official_xml_sha256": sha_hex(&oficial),
            "root_tag": raiz.nome,
        });
        self.numero_atual = Some(n_nfse);
        self.registro.evento(
            "get_nfse",
            "XML da NFS-e guardado no banco de notas",
            json!({ "guardada": guardada, "chaveAcesso": chave, "source": resultado["source"] }),
        );
        Ok(resultado)
    }

    /// Avança o contador de numeração do ambiente. Nunca regride.
    fn avancar_numeracao(&mut self, n_dps: i64) -> Res<Value> {
        self.registro.evento(
            "dps_update",
            "atualizando last_dps.txt do prestador",
            json!({ "last_dps_path": self.last_dps }),
        );
        if n_dps <= 0 {
            return Err(Erro::valor(format!("nDPS emitido inválido: {n_dps}")));
        }
        let anterior = banco::get_contador(&self.last_dps)?.unwrap_or(0);
        let r = if anterior >= n_dps {
            json!({ "last_dps_path": self.last_dps, "previous": anterior, "requested": n_dps, "written": anterior, "updated": false,
                    "reason": "last_dps_atual_ja_e_maior_ou_igual" })
        } else {
            banco::reservar_contador_em(&banco::conn()?, &self.last_dps, n_dps)?;
            json!({ "last_dps_path": self.last_dps, "previous": anterior, "requested": n_dps, "written": n_dps, "updated": true,
                    "reason": "transmissao_http_2xx" })
        };
        self.registro
            .evento("dps_update", "last_dps.txt atualizado", r.clone());
        Ok(r)
    }

    fn rodar(
        &mut self,
        preparar: Option<&dyn Fn(Pendencia) -> Res<Value>>,
        tomador: &str,
        servico: &str,
        valor: &str,
    ) -> Res<Value> {
        self.registro.evento("run", "iniciando workflow", json!({}));
        // montar
        self.registro.evento(
            "build",
            "enviando config final para xml_builder",
            json!({ "config_path": "" }),
        );
        let montada = dps_xml::montar(&self.cfg, &self.ns_nfse)?;
        self.registro.evento(
            "build",
            "xml montado",
            json!({ "idDps": montada.id_dps, "nDPS": montada.n_dps, "serie": montada.serie, "unsigned_xml": "" }),
        );
        // validar
        self.registro
            .evento("validate", "enviando xml para xml_validate", json!({}));
        validacao::validar_dps(&montada.xml)?;
        let validacao_r =
            validacao::seguranca_basica(&montada.xml, &self.ns_nfse, &self.ns_ds, true)?;
        self.registro.evento(
            "validate",
            "xml validado contra XSD e checagens técnicas básicas",
            json!({ "issues_count": validacao_r.get("issues_count") }),
        );
        // assinar
        self.registro
            .evento("sign", "enviando xml validado para xml_signer", json!({}));
        let (assinado, id_assinado) =
            assinatura::assinar_dps(&montada.xml, &self.ns_nfse, &self.material)?;
        let titular = crate::certificado::titular(&self.material.cert_der)
            .map(|t| t.sujeito)
            .unwrap_or_default();
        let mut assinatura_r = json!({
            "signer": "nucleo",
            "idDps": id_assinado,
            "xmlsec_verify_ok": true,
            "signature_localname": "Signature",
            "signature_namespace": self.ns_ds,
            "signed_xml_sha256": sha_hex(&assinado),
            "cert_subject": titular,
            "cert_sha256": self.material.sha256(),
            "additional_certs_count": self.material.adicionais_der.len(),
        });
        self.registro.evento(
            "sign",
            "xml assinado e assinatura conferida localmente",
            json!({ "idDps": id_assinado, "xmlsec_verify_ok": true, "signed_xml": "" }),
        );
        if let Some(preparar) = preparar {
            return preparar(self.pendencia(
                &montada.n_dps, &montada.serie, &montada.id_dps, &assinado, None, "",
            ));
        }
        // payload
        self.registro.evento(
            "payload",
            "enviando xml assinado para payload_builder",
            json!({}),
        );
        let payload_b64 = gzip_b64(&assinado);
        if b64_gunzip(&payload_b64).ok().as_deref() != Some(assinado.as_slice()) {
            return Err(Erro::valor(
                "Payload descompactado nao bate com o XML assinado recebido.",
            ));
        }
        let mut payload_r = json!({
            "signed_xml_sha256": sha_hex(&assinado),
            "payload_roundtrip_sha256": sha_hex(&assinado),
            "payload_roundtrip_equals_signed_xml": true,
            "signed_xml_len": assinado.len(),
            "dpsXmlGZipB64_len": payload_b64.len(),
        });
        self.registro.evento(
            "payload",
            "json do payload montado e validado localmente",
            json!({ "payload_path": "", "dpsXmlGZipB64_len": payload_b64.len() }),
        );

        let antiga = only_chave(&self.cfg.val("subst", "chSubstda", ""));
        let exc = self.pendencia(&montada.n_dps, &montada.serie, &montada.id_dps, &assinado, None, "");
        let (mut pedido, _) = preparar_pendente(
            &self.prestador, tomador, servico, &self.cfg.val("toma", "xNome", ""),
            valor, &exc, &json!({
                "chave": antiga,
                "cMotivo": self.cfg.val("subst", "cMotivo", ""),
                "xMotivo": self.cfg.val("subst", "xMotivo", ""),
            }),
        )?;
        pedido.reservada = true;
        let anterior = reservar_avulsa(&self.prestador, &pedido, &assinado, &self.config_texto, &self.last_dps, self.operacao.as_ref())?;

        // enviar — a falha de transmissão sai CLASSIFICADA (pendência para a fila quando é
        // indisponibilidade; rejeição quando a SEFIN recusou de fato)
        let mut montada = montada;
        let mut assinado = assinado;
        let mut envio = self.enviar_recuperando_e0014(&payload_b64, &montada, &assinado);
        // Virada de leiaute: a SEFIN recusou só pelo leiaute (E1235 que aponta o outro). Ela não
        // processou a DPS, então a MESMA DPS (mesmo número, mesma reserva e mesmo protocolo) vai
        // de novo, uma vez, no leiaute que ela pediu; as próximas notas já saem nele.
        if let Err(e) = &envio
            && e.tipo == "EmissionRejected"
            && let Some(novo) = crate::leiaute::leiaute_pedido_pela_sefin(
                crate::leiaute::do_xml(&montada.xml) == crate::leiaute::Leiaute::Novo,
                e.dado("body"),
            )
        {
            let tp_amb = self.tp_amb()?;
            crate::leiaute::lembrar_aceito(&tp_amb, novo)?;
            crate::registro::aviso(
                "emissao",
                &format!(
                    "A SEFIN de {} passou a exigir o layout {} da NFS-e (E1235). As próximas notas já saem nele.",
                    if tp_amb == "1" { "produção" } else { "homologação" },
                    if novo { "novo (Nota Técnica 009)" } else { "anterior" },
                ),
            );
            self.registro.evento(
                "send",
                "a SEFIN pediu o outro layout (E1235): a mesma DPS vai de novo, no layout aceito",
                json!({ "leiaute": if novo { "novo" } else { "em_vigor" } }),
            );
            if let Some((nova, assinada)) = self.remontar_no_leiaute(&montada, novo)? {
                atualizar_xml_reservado(&self.prestador, &pedido.id, &assinada)?;
                let payload = gzip_b64(&assinada);
                montada = nova;
                assinado = assinada;
                let sha = sha_hex(&assinado);
                assinatura_r["signed_xml_sha256"] = json!(sha);
                payload_r["signed_xml_sha256"] = json!(sha);
                payload_r["payload_roundtrip_sha256"] = json!(sha);
                payload_r["signed_xml_len"] = json!(assinado.len());
                payload_r["dpsXmlGZipB64_len"] = json!(payload.len());
                envio = self.enviar_recuperando_e0014(&payload, &montada, &assinado);
            }
        }
        let dados_pendencia = json!({"protocolo": self.operacao.as_ref().map(|op| &op.protocolo), "id_dps": pedido.id_dps, "n_dps": montada.n_dps});
        let aviso_pendente = |mensagem| {
            let tipo = if antiga.is_empty() { "EmissaoEmFila" } else { "SubstituicaoPendente" };
            Erro::novo(tipo, mensagem).com_dados(dados_pendencia.clone())
        };
        let resposta = match envio {
            Ok(r) => r,
            // Este é o primeiro POST da DPS recém-reservada: uma recusa 4xx prova que a SEFIN
            // não a processou, então a DPS sai da fila e o número volta. (No reenvio, a recusa
            // só prova isso quando o envio anterior também não chegou; ver o reenvio.)
            Err(e) if recusa_sem_processamento(&e) => {
                let dados = if e.dado("status_code").as_i64() == Some(403) {
                    json!({"status_code": 403})
                } else {
                    json!(e.dados)
                };
                let devolvido = concluir_operacao_e_devolver(
                    &self.prestador, &pedido.id, "fila", "rejeitada",
                    &json!({"msg": e.msg, "dados": dados}),
                )?;
                return Err(numero_devolvido(e, &pedido.n_dps, devolvido));
            }
            Err(e) => {
                pedido.nunca_chegou = envio_nao_chegou(&e);
                marcar_falha(&self.prestador, &mut pedido, &e.msg, "fila");
                return Err(aviso_pendente(format!(
                    "O envio ficou pendente. Confira a DPS na fila em Consultar. {e}"
                )));
            }
        };

        let corpo = resposta.get("body").cloned().unwrap_or(Value::Null);
        let chave = chave_da_resposta(&corpo);
        let pos_aceite = (|| -> Res<(Value, bool)> {
            let mut aceito = pedido.clone();
            aceito.chave.clone_from(&chave);
            gravar_meta(&self.prestador, &aceito, "fila")?;
            let nota = self.receber_nota(&corpo, &montada.id_dps, &antiga, Some(&assinado))?;
            let cofre_pendente = !antiga.is_empty()
                && !concluir_substituicao(&self.prestador, &antiga, &chave)?;
            Ok((nota, cofre_pendente))
        })();
        let (nota, cofre_pendente) = match pos_aceite {
            Ok(x) => x,
            // E0014 com outra DPS no lugar: o número já é de outra nota na SEFIN (por exemplo,
            // emitida depois do backup que foi restaurado). Esta DPS não virou nota e não fica
            // na fila; o número continua gasto, porque a outra nota o usa.
            Err(e) if e.tipo == "DpsDivergente" && self.recuperada_e0014 => {
                let erro = numero_de_outra_nota(&pedido.n_dps);
                concluir_operacao(&self.prestador, &pedido.id, "fila", "rejeitada", &json!({"msg": erro.msg, "dados": erro.dados}))?;
                return Err(erro);
            }
            Err(e) => return Err(aviso_pendente(format!(
                "O pós-envio ficou pendente. Confira a DPS na fila em Consultar. {e}"
            ))),
        };
        let n = numero_da_dps(&pedido.n_dps)?;
        let numeracao = json!({
            "last_dps_path": self.last_dps, "previous": anterior,
            "requested": n, "written": n, "updated": true, "reason": "reservada_antes_do_envio",
        });
        let mut resultado = json!({
            "build": { "idDps": montada.id_dps, "nDPS": montada.n_dps, "serie": montada.serie, "warnings": [], "unsigned_xml": "" },
            "validate": validacao_r,
            "sign": sanitizar(&assinatura_r, ""),
            "payload": sanitizar(&payload_r, ""),
            "send": { "status_code": resposta.get("status_code"), "reason": resposta.get("reason"), "response_path": "" },
            "official_nfse": nota,
            "dps_update": numeracao,
            "recuperada_e0014": self.recuperada_e0014,
            "log_path": self.registro.caminho(),
        });
        if cofre_pendente {
            resultado["subst_cofre_pendente"] = json!(true);
        }
        concluir_operacao(&self.prestador, &pedido.id, "fila", "emitida", &resultado)
            .map_err(|e| aviso_pendente(format!("A confirmação local ficou pendente. Confira a fila em Consultar. {e}")))?;
        self.registro
            .evento("run", "workflow finalizado", json!({}));
        self.registro.gravar(Some(true), None);
        Ok(resultado)
    }
}

fn material_do_certificado(prestador: &str, cert: &str) -> Res<Option<Material>> {
    cadastro::material_do_prestador(prestador, if cert.is_empty() { None } else { Some(cert) })
}

const SEM_CERTIFICADO: &str = "Certificado do prestador (ou a senha dele) não encontrado. Importe o certificado em Configurações.";

/// Data de emissão escolhida na tela Emitir: chega como `[dps, dhEmi, AAAA-MM-DD]`, só a data
/// (o protocolo da emissão é calculado sobre ela e fica igual numa nova tentativa). Aqui ela vira
/// data e hora: hoje = o "agora" de sempre (o forçado sai); data passada = aquela data com a hora
/// atual e o fuso local; data futura é recusada (E0008: dhEmi não pode passar do processamento).
/// Um dhEmi completo (data e hora) segue como veio. Devolve também a data passada, para o log.
pub fn normalizar_data_emissao(extra: &Forcados) -> Res<(Forcados, Option<NaiveDate>)> {
    normalizar_data_emissao_em(extra, chrono::Local::now().fixed_offset())
}

pub(crate) fn normalizar_data_emissao_em(
    extra: &Forcados,
    agora: chrono::DateTime<chrono::FixedOffset>,
) -> Res<(Forcados, Option<NaiveDate>)> {
    let mut out = Forcados::new();
    let mut passada = None;
    for ((secao, opcao), valor) in extra {
        if secao != "dps" || opcao != "dhEmi" || aparar(valor).len() != 10 {
            out.push(((secao.clone(), opcao.clone()), valor.clone()));
            continue;
        }
        let data = parse_iso_date(aparar(valor))
            .ok_or_else(|| Erro::valor("Data de emissão inválida."))?;
        let hoje = agora.date_naive();
        if data > hoje {
            return Err(Erro::valor("A data de emissão não pode ser posterior a hoje."));
        }
        if data == hoje {
            continue; // vale o {auto}: a hora exata da montagem
        }
        passada = Some(data);
        out.push((
            (secao.clone(), opcao.clone()),
            format!("{}T{}", data.format("%Y-%m-%d"), agora.format("%H:%M:%S%:z")),
        ));
    }
    Ok((out, passada))
}

/// Emite uma NFS-e para o serviço `servico` do cliente. `ambiente` define o tpAmb ("1" =
/// produção, "2" = homologação). O certificado e a senha dele são lidos do banco; o serviço deve
/// já estar salvo no cadastro do cliente. O XML autorizado vai para o banco de notas.
/// Rejeita uma competência explícita inválida antes de numerar ou transmitir.
fn competencia_validada(extra: &Forcados) -> Res<Option<chrono::NaiveDate>> {
    let Some(valor) = forcado(extra, "dps", "dCompet") else { return Ok(None) };
    let data = parse_iso_date(valor).ok_or_else(|| Erro::valor("Data de competência inválida."))?;
    // A data de emissão é a da DPS: "agora", salvo quando dhEmi vem informado (os testes fixam
    // uma emissão em outra data; o programa sempre usa o relógio).
    let emissao = forcado(extra, "dps", "dhEmi")
        .and_then(|dh| parse_iso_date(dh.get(..10).unwrap_or(dh)))
        .unwrap_or_else(|| chrono::Local::now().date_naive());
    if data > emissao {
        return Err(Erro::valor("A competência não pode ser posterior à data de emissão."));
    }
    Ok(Some(data))
}

pub fn emitir(
    prestador: &str,
    tomador: &str,
    servico: &str,
    cert: &str,
    ambiente: &str,
    extra: &Forcados,
) -> Res<Value> {
    emitir_com(prestador, tomador, servico, cert, ambiente, extra, None)
}

pub(crate) fn validar_leiaute_transmissao(codigo: &str, ambiente: &str) -> Res<()> {
    // Nota que só existe no leiaute novo, num ambiente em que a SEFIN ainda não o aceita: nada é
    // numerado, assinado nem enviado.
    if crate::leiaute::so_no_novo(codigo) && !crate::leiaute::transmissao_liberada(ambiente)
    {
        return Err(Erro::valor(crate::leiaute::recusa(ambiente)));
    }
    Ok(())
}

pub fn emitir_com(
    prestador: &str, tomador: &str, servico: &str, cert: &str,
    ambiente: &str, extra: &Forcados, form_lote: Option<&cadastro::ServicoForm>,
) -> Res<Value> {
    emitir_com_preparo(prestador, tomador, servico, cert, ambiente, extra, form_lote, None, None)
}

pub(crate) fn emitir_com_preparo(
    prestador: &str, tomador: &str, servico: &str, cert: &str,
    ambiente: &str, extra: &Forcados, form_lote: Option<&cadastro::ServicoForm>,
    preparar: Option<&dyn Fn(Pendencia) -> Res<Value>>,
    protocolo: Option<&str>,
) -> Res<Value> {
    let _trava = travar();
    let operacao = if let Some(protocolo) = protocolo {
        let operacao = Operacao::nova(protocolo, &json!([tomador, servico, ambiente, extra]))?;
        if let Some(resposta) = operacao.consultar(prestador)? {
            return Ok(resposta);
        }
        Some(operacao)
    } else { None };
    if cadastro::ambiente_rotulo(ambiente).is_none() {
        return Err(Erro::valor(format!(
            "Ambiente inválido: {}. Use '1' (produção) ou '2' (homologação).",
            pyfmt::repr(ambiente)
        )));
    }
    // Depois do protocolo (calculado sobre a data escolhida, sem a hora).
    let (extra_normalizado, emissao_manual) = normalizar_data_emissao(extra)?;
    let extra = &extra_normalizado;
    if let Some(data) = emissao_manual {
        registro::info(
            "emissao",
            &format!(
                "Data de emissão informada manualmente: {} (prestador={}).",
                data.format("%d/%m/%Y"),
                registro::mascarar(prestador)
            ),
        );
    }
    let form = match form_lote { Some(f) => f.clone(), None => cadastro::get_servico(prestador, tomador, servico)? };
    let competencia = competencia_validada(extra)?;
    let mut erros = form.validate(cadastro::rtc_required(
        prestador,
        &form,
        ambiente,
        competencia,
    )?);
    erros.extend(form.problemas_com_o_prestador(prestador));
    if !erros.is_empty() {
        return Err(Erro::valor(format!(
            "Serviço inválido para emissão:\n- {}",
            erros.join("\n- ")
        )));
    }
    validar_leiaute_transmissao(&form.cTribNac, ambiente)?;
    // O certificado sai do serviço (o próprio ou o de um procurador), não da tela.
    let escolhido = cadastro::cert_da_emissao(prestador, &form)?;
    if escolhido.is_empty() || aparar(cert).is_empty() {
        return Err(Erro::valor(SEM_CERTIFICADO));
    }
    let cert = escolhido.as_str();
    for (nome, valor) in [
        ("prestador", prestador),
        ("tomador", tomador),
        ("cert", cert),
    ] {
        if aparar(valor).is_empty() {
            return Err(Erro::valor(format!(
                "Argumento vazio não permitido: {nome}"
            )));
        }
    }

    let last_dps = cadastro::ensure_last_dps(prestador, ambiente)?;
    let (config_texto, cfg) =
        match config_final_e_texto(prestador, tomador, servico, Some(&form), ambiente, extra) {
            Ok(x) => x,
            // Falta um dado de cadastro; nada foi montado nem enviado. Sai como falha comum de
            // emissão (mensagem limpa), não como "erro inesperado".
            Err(e) if e.tipo == config_dps::TRIBUTOS_INCOMPLETOS => {
                return Err(erro_de_emissao(e.msg, None, None));
            }
            Err(e) => return Err(e),
        };
    let material = cadastro::material_do_prestador(prestador, Some(cert))
        .map_err(|e| erro_de_emissao(e.msg, None, None))?
        .ok_or_else(|| Erro::valor(SEM_CERTIFICADO))?;
    let (ns_nfse, ns_ds) = namespaces()?;
    let mut a = Andamento {
        prestador: aparar(prestador).to_string(),
        cert: cert.to_string(),
        cfg,
        config_texto,
        material,
        sessao: None,
        last_dps,
        ns_nfse,
        ns_ds,
        registro: Registro::novo(),
        numero_atual: None,
        operacao,
        recuperada_e0014: false,
    };
    match a.rodar(preparar, tomador, servico, &form.vServ) {
        Ok(resultado) if preparar.is_some() => Ok(resultado),
        Ok(mut resultado) => {
            let info = json!({
                "prestador": aparar(prestador),
                "tomador": aparar(tomador),
                "config_prestador": cadastro::config_prestador_file(aparar(prestador)),
                "config_tomador": cadastro::config_tomador_file(aparar(prestador), aparar(tomador)),
            });
            if let Some(m) = resultado.as_object_mut() {
                let mut novo = Map::new();
                novo.insert("parse_config".into(), info);
                novo.extend(std::mem::take(m));
                *m = novo;
            }
            a.registro.resultado = Some(resultado.clone());
            a.registro.gravar(Some(true), None);
            Ok(resultado)
        }
        Err(e) => {
            a.registro.evento(
                "run",
                "workflow interrompido por erro",
                json!({ "error": e.msg }),
            );
            a.registro.falhou(&e);
            let tipo_original = e.tipo;
            let erro = match tipo_original {
                "SubstituicaoPendente" | "EmissaoEmFila" => return Err(e),
                "TransmissionPending" | "EmissionRejected" | "TomadorEmEmissao" => e,
                _ => erro_de_emissao(
                    e.msg,
                    None,
                    a.numero_atual.as_deref(),
                ),
            };
            Err(a.registro.anexar_ao_erro(erro, tipo_original))
        }
    }
}

// --------------------------------------------------------------------------------------------- //
// Fila de contingência: DPS assinadas que NÃO puderam ser transmitidas (sem internet / SEFIN
// fora). Mora no banco de dados (tabela pendente: a DPS assinada, a config final da emissão e
// os dados da linha) — nada em pasta.
// Enfileirar reserva a numeração. O número só volta quando se sabe que a SEFIN não tem a DPS
// (nenhuma tentativa chegou, a consulta confirmou a ausência com E2404, ou a SEFIN recusou um
// envio sem tentativa anterior incerta); enquanto houver dúvida, ele fica com a DPS.
// situacao: 'fila' (aguardando envio), 'cancelada' (tirada da fila pelo usuário) ou
// 'descartada' (o usuário não quis enfileirar) — as duas últimas ficam só para auditoria.
// --------------------------------------------------------------------------------------------- //
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PendenteInfo {
    pub id: String,
    pub tomador: String,
    pub tomador_nome: String,
    pub grupo: String,
    pub servico: String,
    pub n_dps: String,
    pub serie: String,
    pub id_dps: String,
    pub tp_amb: String,
    pub valor: String,
    pub criado_em: String,
    pub ultima_tentativa: String,
    pub ultimo_erro: String,
    /// Preenchida = a SEFIN JÁ aceitou esta DPS: o reenvio NÃO retransmite, só conclui.
    pub chave: String,
    /// Emissão de SUBSTITUIÇÃO enfileirada: chave da nota antiga + motivo.
    pub subst_chave: String,
    pub subst_cmotivo: String,
    pub subst_xmotivo: String,
    /// O certificado que assinou a DPS ("" = fila antiga: o certificado padrão do prestador).
    pub cert: String,
    pub reservada: bool,
    /// true = nenhuma tentativa desta DPS pode ter sido processada pela SEFIN (o pedido nem saiu
    /// ou ela respondeu 408/429). Falso por padrão: fila antiga e envio em curso são incertos.
    pub nunca_chegou: bool,
}

fn meta_de(p: &PendenteInfo) -> String {
    jsonpy::dumps(
        &serde_json::to_value(p).unwrap_or(Value::Null),
        jsonpy::Formato::UTF8,
    )
}

fn gravar_meta(prestador: &str, p: &PendenteInfo, situacao: &str) -> Res<()> {
    let con = banco::conn()?;
    con.execute(
        "UPDATE pendente SET meta=?1 WHERE prestador=?2 AND id=?3 AND situacao=?4",
        params![meta_de(p), prestador, p.id, situacao],
    )?;
    Ok(())
}

fn inserir_pendente(
    con: &rusqlite::Connection,
    prestador: &str,
    p: &PendenteInfo,
    situacao: &str,
    xml: &[u8],
    config: &str,
) -> Res<()> {
    con.execute(
        "INSERT INTO pendente (prestador,id,situacao,meta,xml,config) VALUES (?1,?2,?3,?4,?5,?6)",
        params![prestador, p.id, situacao, meta_de(p), xml, config],
    )?;
    Ok(())
}

pub(crate) fn tomador_em_emissao(
    con: &rusqlite::Connection, prestador: &str, tomador: &str,
) -> Res<bool> {
    Ok(con.query_row(
        "SELECT EXISTS(SELECT 1 FROM pendente WHERE prestador=?1 AND situacao IN ('fila','lote')
               AND CASE WHEN json_valid(meta) THEN json_extract(meta, '$.tomador') END=?2)
             OR EXISTS(SELECT 1 FROM lote_reserva WHERE prestador=?1 AND tomador=?2)",
        params![prestador, tomador],
        |r| r.get(0),
    )?)
}

pub(crate) fn reservar_dps_em(
    con: &rusqlite::Connection, prestador: &str, p: &PendenteInfo, situacao: &str,
    xml: &[u8], config: &str, contador: &str,
) -> Res<i64> {
    let n = numero_da_dps(&p.n_dps)?;
    let anterior = banco::get_contador_em(con, contador)?.unwrap_or(0);
    let reuso = cadastro::consumir_dps_livre_em(con, prestador, &p.tp_amb, cadastro::numero_da_serie(&p.serie)?, n)?;
    if n <= anterior && !reuso {
        return Err(Erro::novo(
            "ConflitoDeRevisao",
            "A numeração mudou ou esta DPS já foi reservada. Confira a fila e gere uma nova prévia.",
        ));
    }
    if identidade_ocupada(con, prestador, p)? {
        return Err(Erro::valor("Já existe uma DPS com esta identidade. Confira a fila de envio."));
    }
    inserir_pendente(con, prestador, p, situacao, xml, config)?;
    banco::reservar_contador_em(con, contador, n)?;
    Ok(anterior)
}

/// Outra DPS (na fila, enviada, cancelada para conferência ou rejeitada sem devolução) já tem
/// este id ou este idDps. As DPS cujo número voltou não ocupam mais a identidade.
fn identidade_ocupada(con: &rusqlite::Connection, prestador: &str, p: &PendenteInfo) -> Res<bool> {
    Ok(con.query_row(
        "SELECT EXISTS(SELECT 1 FROM pendente WHERE prestador=?1
           AND situacao NOT GLOB 'lote_desreservada_*' AND instr(id, '~')=0
           AND (id=?2 OR (CASE WHEN json_valid(meta) THEN json_extract(meta, '$.id_dps') END=?3
                       AND CASE WHEN json_valid(meta) THEN json_extract(meta, '$.tp_amb') END=?4)))",
        params![prestador, p.id, p.id_dps, p.tp_amb], |r| r.get(0),
    )?)
}

// Chamado na transação que retira da fila do lote a DPS que a SEFIN não processou.
pub(crate) fn liberar_numero_de_lote(
    con: &rusqlite::Connection, prestador: &str, p: &PendenteInfo,
) -> Res<()> {
    let alteradas = con.execute(
        "UPDATE pendente SET situacao='lote_desreservada_' || lower(hex(randomblob(8)))
         WHERE prestador=?1 AND id=?2 AND situacao='lote'",
        params![prestador, p.id],
    )?;
    if alteradas != 1 {
        return Err(Erro::valor("Esta DPS mudou durante a conferência. Atualize o histórico do lote."));
    }
    cadastro::devolver_dps_em(con, prestador, &p.tp_amb, cadastro::numero_da_serie(&p.serie)?, numero_da_dps(&p.n_dps)?)
}

/// Tira da identidade ocupada uma DPS da fila que a SEFIN certamente não processou e devolve o
/// número dela. A linha fica para o histórico, com o id marcado (`<id>~<aleatório>`), e a
/// operação que a criou passa a apontar para esse id. Devolve false (e nada muda) se a DPS não
/// está mais nessa situação: o número nunca volta duas vezes.
fn devolver_dps_da_fila_em(
    con: &rusqlite::Connection, prestador: &str, id: &str, situacao: &str,
) -> Res<bool> {
    let Some(p) = liberar_identidade_em(con, prestador, id, situacao)? else { return Ok(false) };
    cadastro::devolver_dps_em(con, prestador, &p.tp_amb, cadastro::numero_da_serie(&p.serie)?, numero_da_dps(&p.n_dps)?)?;
    Ok(true)
}

/// A linha da DPS deixa de ocupar o número: o id e o idDps ganham a marca `~<aleatório>` (o
/// histórico continua, com a DPS assinada) e a operação que a criou passa a apontar para o id
/// novo. Versões anteriores do Baiacu também deixam de vê-la como dona do número. Devolve a DPS
/// como era, ou None se a linha não está nessa situação.
fn liberar_identidade_em(
    con: &rusqlite::Connection, prestador: &str, id: &str, situacao: &str,
) -> Res<Option<PendenteInfo>> {
    let meta: Option<String> = con.query_row(
        "SELECT meta FROM pendente WHERE prestador=?1 AND id=?2 AND situacao=?3",
        params![prestador, id, situacao], |r| r.get(0),
    ).optional()?;
    let Some(meta) = meta else { return Ok(None) };
    let p: PendenteInfo = serde_json::from_str(&meta)?;
    let sufixo: String = con.query_row("SELECT lower(hex(randomblob(8)))", [], |r| r.get(0))?;
    let novo = format!("{id}~{sufixo}");
    let mut dados: Value = serde_json::from_str(&meta)?;
    dados["id"] = json!(novo);
    if !p.id_dps.is_empty() {
        dados["id_dps"] = json!(format!("{}~{sufixo}", p.id_dps));
    }
    dados["numero_devolvido"] = json!(true);
    con.execute(
        "UPDATE pendente SET id=?4, meta=?5 WHERE prestador=?1 AND id=?2 AND situacao=?3",
        params![prestador, id, situacao, novo, jsonpy::dumps(&dados, jsonpy::Formato::UTF8)],
    )?;
    con.execute(
        "UPDATE emissao_operacao SET dps=?3 WHERE prestador=?1 AND dps=?2",
        params![prestador, id, novo],
    )?;
    Ok(Some(p))
}

// --------------------------------------------------------------------------------------------- //
// Conferência da numeração com o Cofre
// --------------------------------------------------------------------------------------------- //
// O Cofre tem todas as NFS-e emitidas pelo prestador (o ADN distribui as emitidas por qualquer
// sistema), e o XML de cada uma traz a DPS que a gerou. Com ele em dia, todo número da série em
// uso que não virou nota e não está numa DPS ainda incerta pode voltar: o contador recua até a
// maior DPS com nota, e os números abaixo dela que ficaram sem nota viram números livres (os
// primeiros a ser usados).

/// (número, série) de cada DPS do ambiente que virou NFS-e, pelas notas emitidas no Cofre, e
/// quantas notas emitidas o Cofre tem no ambiente.
fn dps_com_nota(prestador: &str, ambiente: &str) -> Res<(Vec<(i64, i64)>, usize)> {
    // Uma conexão para todas as notas: abrir o Cofre a cada XML levava minutos com milhares.
    let leitor = cofre::LeitorXml::novo()?;
    let notas = leitor.emitidas(prestador, ambiente)?;
    let campo = |nome: &str| regex::Regex::new(&format!(r"<(?:\w+:)?{nome}>\s*([0-9]+)\s*</(?:\w+:)?{nome}>")).unwrap();
    let (re_amb, re_serie, re_numero) = (campo("tpAmb"), campo("serie"), campo("nDPS"));
    let mut dps = Vec::new();
    for (id, chave) in &notas {
        let xml = leitor.xml(*id)?;
        let texto = String::from_utf8_lossy(&xml);
        let inf = texto.find("infDPS").map(|i| &texto[i..]).ok_or_else(|| Erro::valor(format!(
            "A NFS-e {chave} do Cofre não traz a DPS que a gerou: não dá para conferir a numeração por ela."
        )))?;
        let ler = |re: &regex::Regex| re.captures(inf).and_then(|c| c[1].parse::<i64>().ok());
        if ler(&re_amb).is_some_and(|amb| amb.to_string() != ambiente) {
            continue;
        }
        let (Some(numero), Some(serie)) = (ler(&re_numero), ler(&re_serie)) else {
            return Err(Erro::valor(format!(
                "A NFS-e {chave} do Cofre está sem a série ou o número da DPS: não dá para conferir a numeração por ela."
            )));
        };
        dps.push((numero, serie));
    }
    Ok((dps, notas.len()))
}

/// "87-129, 131" a partir de números em ordem.
fn faixas(numeros: &[i64]) -> String {
    let mut trechos: Vec<Faixa> = Vec::new();
    for &n in numeros {
        match trechos.last_mut() {
            Some((_, fim)) if *fim + 1 == n => *fim = n,
            _ => trechos.push((n, n)),
        }
    }
    texto_das_faixas(&trechos)
}

/// Números seguidos, do primeiro ao último.
type Faixa = (i64, i64);

fn texto_das_faixas(trechos: &[Faixa]) -> String {
    let partes: Vec<String> = trechos
        .iter()
        .map(|(inicio, fim)| if inicio == fim { inicio.to_string() } else { format!("{inicio}-{fim}") })
        .collect();
    partes.join(", ")
}

/// Os números de `inicio` a `fim` que não estão em `fora`, em faixas: o número da DPS vai até 15
/// dígitos, e listar um a um os de um intervalo desses toma a memória toda do computador.
fn faixas_sem(inicio: i64, fim: i64, fora: &std::collections::BTreeSet<i64>) -> Vec<Faixa> {
    let mut trechos = Vec::new();
    let mut proximo = inicio;
    if inicio <= fim {
        for &n in fora.range(inicio..=fim) {
            if n > proximo {
                trechos.push((proximo, n - 1));
            }
            proximo = n + 1;
        }
    }
    if proximo <= fim {
        trechos.push((proximo, fim));
    }
    trechos
}

fn quantos(trechos: &[Faixa]) -> i64 {
    trechos.iter().map(|(inicio, fim)| fim - inicio + 1).sum()
}

/// Tantos números seguidos sem nota nenhuma são um salto da numeração (outra sequência, de outro
/// sistema ou de um ajuste antigo), e não números a devolver.
const SALTO_DA_NUMERACAO: i64 = 10_000;

/// O trecho da numeração em que o Baiacu está: o primeiro número dele e o maior número preso
/// (ou `inicio - 1`). Um salto que o contador já passou começa o trecho; as DPS depois de um
/// salto que ele ainda não alcançou são de outra sequência e não puxam o contador.
fn trecho_da_numeracao(piso: i64, contador: i64, presos: &std::collections::BTreeSet<i64>) -> (i64, i64) {
    let mut inicio = piso.max(1);
    let mut ultimo = inicio - 1;
    for &n in presos.range(inicio..) {
        if n - ultimo > SALTO_DA_NUMERACAO {
            if contador < n {
                break;
            }
            inicio = n;
        }
        ultimo = n;
    }
    (inicio, ultimo)
}

/// Confere a numeração de DPS do prestador no ambiente com o Cofre e, se `aplicar`, devolve os
/// números que não viraram nota na série em uso (para a SEFIN, a DPS é única por série e número;
/// notas de outras séries, como as do Emissor Nacional, não contam). Exige o Cofre em dia nesse
/// ambiente. DPS que ainda podem ter chegado à SEFIN (na fila, em lote, canceladas aguardando
/// conferência) prendem o número. Números abaixo de um salto da numeração (manual, ou mais de
/// `SALTO_DA_NUMERACAO` números seguidos sem nota) não voltam.
pub fn conferir_numeracao(prestador: &str, ambiente: &str, aplicar: bool) -> Res<Value> {
    use std::collections::{BTreeMap, BTreeSet};
    if cadastro::ambiente_rotulo(ambiente).is_none() {
        return Err(Erro::valor("Ambiente de emissão inválido."));
    }
    let _trava = travar();
    let sincronizado: Option<(String, i64)> = cofre::conn()?.query_row(
        "SELECT quando, em_dia FROM cursor WHERE dono=?1 AND amb=?2",
        params![prestador, ambiente], |r| Ok((r.get(0)?, r.get(1)?)),
    ).optional()?;
    let Some((sincronizado_em, 1)) = sincronizado else {
        return Err(Erro::valor(
            "Sincronize o Cofre deste prestador neste ambiente até ficar em dia antes de conferir a numeração.",
        ));
    };
    let (com_nota, notas) = dps_com_nota(prestador, ambiente)?;
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let serie = cadastro::serie_em(&tx, prestador, ambiente)?;
    let mut notas_por_serie: BTreeMap<String, usize> = BTreeMap::new();
    for (_, s) in &com_nota {
        *notas_por_serie.entry(format!("{s:05}")).or_default() += 1;
    }
    let numeros_com_nota: BTreeSet<i64> = com_nota.iter().filter(|(_, s)| *s == serie).map(|(n, _)| *n).collect();
    // As DPS guardadas da série: as que ainda podem ter chegado prendem o número; as demais
    // (rejeitadas, canceladas com a ausência confirmada, descartadas, de lote arquivado) só o
    // prendem se viraram nota.
    let linhas: Vec<(String, String, String)> = {
        let mut st = tx.prepare(
            "SELECT id, situacao, meta FROM pendente WHERE prestador=?1 AND instr(id, '~')=0
               AND situacao NOT GLOB 'lote_desreservada_*'",
        )?;
        st.query_map([prestador], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?
    };
    // Uma DPS tirada da fila que aguarda a conferência na SEFIN fica resolvida pelo Cofre quando
    // a última tentativa foi bem antes da sincronização em dia: se tivesse virado nota, o ADN já
    // a teria distribuído.
    let quando = |texto: &str| chrono::NaiveDateTime::parse_from_str(texto.get(..19).unwrap_or(texto), "%Y-%m-%dT%H:%M:%S").ok();
    let cofre_em_dia = quando(&sincronizado_em);
    let resolvida_pelo_cofre = |p: &PendenteInfo| {
        let tentativa = [&p.ultima_tentativa, &p.criado_em].into_iter().filter_map(|t| quando(t)).max();
        matches!((tentativa, cofre_em_dia), (Some(t), Some(c)) if c - t >= chrono::Duration::hours(24))
    };
    let mut incertas = BTreeSet::new();
    let mut conferidas_pelo_cofre = BTreeSet::new();
    let mut guardadas: BTreeMap<i64, Vec<(String, String)>> = BTreeMap::new();
    for (id, situacao, meta) in linhas {
        let Ok(p) = serde_json::from_str::<PendenteInfo>(&meta) else { continue };
        let (Ok(numero), Ok(s)) = (numero_da_dps(&p.n_dps), cadastro::numero_da_serie(&p.serie)) else { continue };
        if p.tp_amb != ambiente || s != serie {
            continue;
        }
        let sem_chave = p.chave.trim().is_empty();
        if situacao == CANCELADA_CONFERIR && sem_chave && !numeros_com_nota.contains(&numero) && resolvida_pelo_cofre(&p) {
            conferidas_pelo_cofre.insert(numero);
            guardadas.entry(numero).or_default().push((id, situacao));
        } else if matches!(situacao.as_str(), "fila" | "lote" | CANCELADA_CONFERIR | "emitida") || !sem_chave {
            incertas.insert(numero);
        } else {
            guardadas.entry(numero).or_default().push((id, situacao));
        }
    }
    let caminho = cadastro::last_dps_file(prestador, Some(ambiente));
    let contador = banco::get_contador_em(&tx, &caminho)?.unwrap_or(0);
    let piso = banco::get_contador_em(&tx, &format!("{caminho}#piso"))?.unwrap_or(0);
    let proximo_antes = cadastro::proximo_dps_em(&tx, prestador, ambiente)?;
    let presos: BTreeSet<i64> = numeros_com_nota.iter().chain(&incertas).copied().collect();
    let maior_com_nota = numeros_com_nota.iter().next_back().copied().unwrap_or(0);
    let (inicio, novo_contador) = trecho_da_numeracao(piso, contador, &presos);
    // Cada intervalo entre dois números presos do trecho tem no máximo SALTO_DA_NUMERACAO.
    let livres: Vec<i64> = faixas_sem(inicio, novo_contador, &presos).into_iter().flat_map(|(a, b)| a..=b).collect();
    let sem_nota = faixas_sem(inicio, contador, &presos);
    let outra_sequencia: Vec<i64> = presos.range(novo_contador + 1..).copied().collect();
    // Os números que uma conferência anterior (ou uma recusa da SEFIN) já devolveu continuam
    // livres: não contam de novo como devolvidos.
    let ja_livres: BTreeSet<i64> = {
        let mut st = tx.prepare(
            "SELECT numero FROM dps_numero_livre WHERE prestador=?1 AND ambiente=?2 AND serie=?3",
        )?;
        st.query_map(params![prestador, ambiente, serie], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    let livres_conjunto: BTreeSet<i64> = livres.iter().copied().collect();
    let devolvidos = faixas_sem(inicio, contador, &presos.union(&ja_livres).copied().collect());
    let quantidade_devolvida = quantos(&devolvidos);
    let continuam_livres: Vec<i64> = livres.iter().copied().filter(|n| ja_livres.contains(n)).collect();
    // Devolvidos que viraram nota (por outro sistema, por exemplo) ou ainda podem ter chegado à
    // SEFIN saem da lista; os acima do novo contador voltam pelo próprio contador.
    let retirados: Vec<i64> = ja_livres
        .iter()
        .copied()
        .filter(|n| !livres_conjunto.contains(n) && (presos.contains(n) || *n > contador))
        .collect();
    let muda = !devolvidos.is_empty() || !retirados.is_empty() || novo_contador != contador
        || ja_livres.iter().any(|n| !livres_conjunto.contains(n));
    if aplicar {
        for &(a, b) in &sem_nota {
            for (id, situacao) in guardadas.range(a..=b).flat_map(|(_, dps)| dps) {
                let situacao = if situacao == CANCELADA_CONFERIR {
                    // Conferida pelo Cofre: o cancelamento fica confirmado, como na consulta.
                    concluir_operacao_em(&tx, prestador, id, CANCELADA_CONFERIR, "cancelada", &Value::Null)?;
                    "cancelada"
                } else {
                    situacao.as_str()
                };
                liberar_identidade_em(&tx, prestador, id, situacao)?;
            }
        }
        tx.execute(
            "DELETE FROM dps_numero_livre WHERE prestador=?1 AND ambiente=?2 AND serie=?3",
            params![prestador, ambiente, serie],
        )?;
        for numero in &livres {
            tx.execute(
                "INSERT INTO dps_numero_livre (prestador, ambiente, serie, numero) VALUES (?1, ?2, ?3, ?4)",
                params![prestador, ambiente, serie, numero],
            )?;
        }
        banco::set_contador_em(&tx, &caminho, novo_contador)?;
    }
    let proximo_depois = if aplicar {
        cadastro::proximo_dps_em(&tx, prestador, ambiente)?
    } else {
        livres.first().copied().unwrap_or(novo_contador + 1)
    };
    tx.commit()?;
    if aplicar {
        registro::info("emissao", &format!(
            "Numeração conferida com o Cofre: ambiente {ambiente}, série {serie:05}, último reservado {contador} -> {novo_contador}, {quantidade_devolvida} número(s) devolvido(s), {} DPS em outra sequência.",
            outra_sequencia.len()
        ));
    }
    Ok(json!({
        "ambiente": ambiente,
        "serie": format!("{serie:05}"),
        "cofre_em_dia_desde": sincronizado_em,
        "notas_no_cofre": notas,
        "notas_por_serie": notas_por_serie,
        "dps_com_nota_na_serie": numeros_com_nota.len(),
        "maior_dps_com_nota": maior_com_nota,
        // Só as que ainda não têm nota no Cofre: as que viraram nota já contam acima.
        "dps_incertas": incertas.difference(&numeros_com_nota).collect::<Vec<_>>(),
        "canceladas_conferidas_pelo_cofre": conferidas_pelo_cofre.iter().collect::<Vec<_>>(),
        "contador_antes": contador,
        "contador_depois": novo_contador,
        "proximo_antes": proximo_antes,
        "proximo_depois": proximo_depois,
        "devolvidos": texto_das_faixas(&devolvidos),
        "quantidade_devolvida": quantidade_devolvida,
        // DPS bem acima da sequência do Baiacu (um salto antes delas): não puxam a numeração.
        "outra_sequencia": faixas(&outra_sequencia),
        "livres_abaixo": faixas(&livres),
        "ja_devolvidos": faixas(&continuam_livres),
        "quantidade_ja_devolvida": continuam_livres.len(),
        "retirados": faixas(&retirados),
        "quantidade_retirada": retirados.len(),
        "muda": muda,
        "piso": piso,
        "aplicado": aplicar,
    }))
}


/// Depois da recusa "o número já foi usado por outra nota" (E0014): leva a numeração para depois
/// dos números seguidos, a partir de `n_dps`, que o Cofre mostra com nota nesta série. Com o Cofre
/// atrasado, pula ao menos o número recusado, como antes. Só avança: nunca devolve número, e tira
/// da lista de devolvidos os que o Cofre mostra com nota. A tela chama logo depois de sincronizar
/// o Cofre (quando a pessoa pode), para a próxima nota sair com o número certo.
pub fn pular_numeros_usados(prestador: &str, ambiente: &str, n_dps: &str) -> Res<Value> {
    use std::collections::BTreeSet;
    if cadastro::ambiente_rotulo(ambiente).is_none() {
        return Err(Erro::valor("Ambiente de emissão inválido."));
    }
    let recusado = numero_da_dps(n_dps).map_err(|_| Erro::valor("Número da DPS inválido."))?;
    if recusado <= 0 {
        return Err(Erro::valor("Número da DPS inválido."));
    }
    let _trava = travar();
    let em_dia: bool = cofre::conn()?
        .query_row(
            "SELECT em_dia FROM cursor WHERE dono=?1 AND amb=?2",
            params![prestador, ambiente],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some_and(|v| v == 1);
    let (com_nota, _) = dps_com_nota(prestador, ambiente)?;
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let serie = cadastro::serie_em(&tx, prestador, ambiente)?;
    let usados: BTreeSet<i64> = com_nota.iter().filter(|(_, s)| *s == serie).map(|(n, _)| *n).collect();
    // Os números seguidos com nota depois do recusado (as notas emitidas depois do backup).
    let mut ate = recusado;
    for &n in usados.range(recusado + 1..) {
        if n != ate + 1 {
            break;
        }
        ate = n;
    }
    let caminho = cadastro::last_dps_file(prestador, Some(ambiente));
    let contador = banco::get_contador_em(&tx, &caminho)?.unwrap_or(0);
    let proximo_antes = cadastro::proximo_dps_em(&tx, prestador, ambiente)?;
    let mut retirados = 0;
    for &n in usados.iter().chain(std::iter::once(&recusado)) {
        retirados += tx.execute(
            "DELETE FROM dps_numero_livre WHERE prestador=?1 AND ambiente=?2 AND serie=?3 AND numero=?4",
            params![prestador, ambiente, serie, n],
        )?;
    }
    if ate > contador {
        banco::set_contador_em(&tx, &caminho, ate)?;
    }
    let proximo = cadastro::proximo_dps_em(&tx, prestador, ambiente)?;
    tx.commit()?;
    registro::info("emissao", &format!(
        "Numeração depois da DPS {recusado} já usada na SEFIN: ambiente {ambiente}, série {serie:05}, Cofre {}, com nota até {ate}, contador {contador} -> {}, {retirados} número(s) tirado(s) dos devolvidos, próximo {proximo_antes} -> {proximo}.",
        if em_dia { "em dia" } else { "atrasado" },
        contador.max(ate)
    ));
    Ok(json!({
        "ambiente": ambiente,
        "serie": format!("{serie:05}"),
        "recusado": recusado,
        "com_nota_ate": ate,
        "cofre_em_dia": em_dia,
        "proximo_antes": proximo_antes,
        "proximo": proximo,
    }))
}

/// Conclui a operação da DPS e, na mesma transação, devolve o número se `devolver`.
fn concluir_e_devolver_se(
    prestador: &str, id: &str, origem: &str, destino: &str, resultado: &Value, devolver: bool,
) -> Res<bool> {
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    // Só a conclusão que de fato tirou a DPS da situação de origem devolve o número.
    let mudou = concluir_operacao_em(&tx, prestador, id, origem, destino, resultado)? == 1;
    let devolvido = devolver && mudou && devolver_dps_da_fila_em(&tx, prestador, id, destino)?;
    tx.commit()?;
    Ok(devolvido)
}

fn concluir_operacao_e_devolver(
    prestador: &str, id: &str, origem: &str, destino: &str, resultado: &Value,
) -> Res<bool> {
    concluir_e_devolver_se(prestador, id, origem, destino, resultado, true)
}

/// O que fazer quando a SEFIN já tem outra nota com o número da DPS.
const ACERTAR_NUMERACAO: &str =
    "Sincronize o Cofre e use Conferir numeração, em Configurações, para acertar o próximo número.";

/// A recusa conta ao usuário que o número da DPS não foi gasto.
/// A SEFIN tem outra DPS com este número (E0014 e o XML dela não é o desta DPS).
fn numero_de_outra_nota(n_dps: &str) -> Erro {
    Erro::novo(
        "EmissionRejected",
        format!("O número {n_dps} da DPS já foi usado na SEFIN por outra nota (por exemplo, emitida depois do backup que foi restaurado). Esta nota não foi emitida. {ACERTAR_NUMERACAO}"),
    )
    .com_dados(json!({
        "status_code": 400, "numero_de_outra_nota": true, "n_dps": aparar(n_dps),
        // A tela que acerta a numeração sozinha tira esta frase da mensagem.
        "orientacao": ACERTAR_NUMERACAO,
        "body": {"erros": [{"Codigo": "E0014"}]},
    }))
}

fn numero_devolvido(e: Erro, n_dps: &str, devolvido: bool) -> Erro {
    if !devolvido {
        return e;
    }
    let mut e = com_dado(e, "numero_devolvido", json!(true));
    e.msg = format!("{} A DPS nº {n_dps} não chegou a ser processada: o número volta para a próxima nota.", e.msg);
    e
}

/// Numa recusa que é só de leiaute (E1235 que aponta o outro), grava o leiaute que a SEFIN pediu
/// e diz isso na mensagem. Vale para o reenvio da fila e do lote, em que a DPS já vem assinada: ela
/// fica recusada (a SEFIN não a processou), e as próximas notas já saem no leiaute certo.
fn registrar_leiaute_pedido(tp_amb: &str, assinado: &[u8], mut e: Erro) -> Erro {
    if e.tipo != "EmissionRejected" {
        return e;
    }
    let novo_enviado = crate::leiaute::do_xml(assinado) == crate::leiaute::Leiaute::Novo;
    if let Some(novo) = crate::leiaute::leiaute_pedido_pela_sefin(novo_enviado, e.dado("body"))
        && crate::leiaute::lembrar_aceito(tp_amb, novo).is_ok()
    {
        crate::registro::aviso(
            "emissao",
            &format!("A SEFIN passou a exigir o layout {} da NFS-e (E1235, ambiente {tp_amb}).", if novo { "novo" } else { "anterior" }),
        );
        e.msg = format!(
            "{} A SEFIN passou a exigir o layout {} da NFS-e: as próximas notas já saem nele.",
            e.msg,
            if novo { "novo (Nota Técnica 009)" } else { "anterior" }
        );
    }
    e
}

/// Troca a DPS assinada guardada na reserva (a mesma DPS, montada de novo no leiaute que a SEFIN
/// pediu), para a fila e o reenvio usarem a versão que foi de fato transmitida.
fn atualizar_xml_reservado(prestador: &str, id: &str, xml: &[u8]) -> Res<()> {
    let mudou = banco::conn()?.execute(
        "UPDATE pendente SET xml=?3 WHERE prestador=?1 AND id=?2 AND situacao='fila'",
        params![prestador, id, xml],
    )?;
    if mudou != 1 {
        return Err(Erro::valor("A DPS reservada mudou durante o envio. Confira a fila em Consultar."));
    }
    Ok(())
}

fn reservar_avulsa(
    prestador: &str, p: &PendenteInfo, xml: &[u8], config: &str, contador: &str,
    operacao: Option<&Operacao>,
) -> Res<i64> {
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if !p.subst_chave.is_empty() && nota_em_substituicao(&tx, prestador, &p.subst_chave)? {
        return Err(substituicao_pendente("Já existe uma substituição pendente para esta nota. Confira a fila em Consultar e sincronize o Cofre."));
    }
    let anterior = reservar_dps_em(&tx, prestador, p, "fila", xml, config, contador)?;
    if let Some(op) = operacao {
        tx.execute(
            "INSERT INTO emissao_operacao (prestador,protocolo,solicitacao,dps,situacao) VALUES (?1,?2,?3,?4,'fila')",
            params![prestador, op.protocolo, op.solicitacao, p.id],
        )?;
    }
    tx.commit()?;
    Ok(anterior)
}

fn nota_em_substituicao(con: &rusqlite::Connection, prestador: &str, chave: &str) -> Res<bool> {
    Ok(con.query_row(
            "SELECT EXISTS(SELECT 1 FROM pendente WHERE prestador=?1 AND situacao IN ('fila','lote','cancelada_conferir')
                          AND CASE WHEN json_valid(meta) THEN json_extract(meta, '$.subst_chave') END=?2)
             OR EXISTS(SELECT 1 FROM subst_pendente WHERE prestador=?1 AND chave_antiga=?2)",
        params![prestador, chave], |r| r.get(0),
    )?)
}

/// Muda a situação da DPS; devolve quantas linhas mudaram (0 = ela já não estava nessa situação).
fn arquivar_pendente(
    con: &rusqlite::Connection, prestador: &str, id: &str, situacao: &str, destino: &str,
) -> Res<usize> {
    Ok(con.execute(
        "UPDATE pendente SET situacao=?4 WHERE prestador=?1 AND id=?2 AND situacao=?3",
        params![prestador, id, situacao, destino],
    )?)
}

struct Operacao {
    protocolo: String,
    solicitacao: String,
}

impl Operacao {
    fn nova(protocolo: &str, argumentos: &Value) -> Res<Self> {
        if protocolo.len() != 32 || !protocolo.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Erro::valor("O protocolo da emissão é inválido."));
        }
        Ok(Self {
            protocolo: protocolo.to_ascii_lowercase(),
            solicitacao: sha_hex(&serde_json::to_vec(argumentos)?),
        })
    }

    fn consultar(&self, prestador: &str) -> Res<Option<Value>> {
        let registro: Option<(String, String, String)> = banco::conn()?.query_row(
            "SELECT solicitacao,situacao,resultado FROM emissao_operacao WHERE prestador=?1 AND protocolo=?2",
            params![prestador, self.protocolo], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).optional()?;
        let Some((solicitacao, situacao, resultado)) = registro else { return Ok(None); };
        if solicitacao != self.solicitacao {
            return Err(Erro::valor("Este protocolo já pertence a outro pedido de emissão."));
        }
        match situacao.as_str() {
            "emitida" => Ok(Some(serde_json::from_str(&resultado)?)),
            "rejeitada" => {
                let erro: Value = serde_json::from_str(&resultado)?;
                Err(Erro::novo("EmissionRejected", erro["msg"].as_str().unwrap_or("Emissão rejeitada."))
                    .com_dados(erro["dados"].clone()))
            }
            "cancelada" | "cancelada_conferir" => Err(Erro::novo(
                "EmissaoCancelada", "O envio deste pedido foi cancelado. Confira a DPS em Consultar.",
            )),
            _ => Err(Erro::novo("EmissaoEmFila", "Este pedido já está na fila. Confira a DPS em Consultar.")
                .com_dados(json!({"protocolo": self.protocolo}))),
        }
    }
}

fn concluir_operacao(prestador: &str, id: &str, origem: &str, destino: &str, resultado: &Value) -> Res<()> {
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    concluir_operacao_em(&tx, prestador, id, origem, destino, resultado)?;
    tx.commit()?;
    Ok(())
}

fn concluir_operacao_em(con: &rusqlite::Connection, prestador: &str, id: &str, origem: &str, destino: &str, resultado: &Value) -> Res<usize> {
    let mudou = arquivar_pendente(con, prestador, id, origem, destino)?;
    con.execute(
        "UPDATE emissao_operacao SET situacao=?3,resultado=?4 WHERE prestador=?1 AND dps=?2 AND situacao=?5",
        params![prestador, id, destino, resultado.to_string(), origem],
    )?;
    Ok(mudou)
}

fn numero_da_dps(texto: &str) -> Res<i64> {
    aparar(texto).parse::<i64>().map_err(|_| {
        Erro::valor(format!(
            "invalid literal for int() with base 10: {}",
            pyfmt::repr(texto)
        ))
    })
}

/// Coloca a DPS assinada na fila e RESERVA o número dela no contador do ambiente (a próxima
/// emissão usa o número seguinte). `subst` (opcional): {"chave","cMotivo","xMotivo"} de uma
/// emissão de SUBSTITUIÇÃO — a nota antiga é marcada quando o reenvio conclui.
pub fn enqueue_pendente(
    prestador: &str,
    tomador: &str,
    servico: &str,
    tomador_nome: &str,
    valor: &str,
    exc: &Pendencia,
    subst: &Value,
) -> Res<PendenteInfo> {
    let (p, assinado) = preparar_pendente(prestador, tomador, servico, tomador_nome, valor, exc, subst)?;
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let existente: Option<(String, Vec<u8>, String)> = tx.query_row(
        "SELECT situacao,xml,meta FROM pendente WHERE prestador=?1
           AND situacao NOT GLOB 'lote_desreservada_*' AND instr(id, '~')=0
           AND (id=?2 OR (?3<>'' AND CASE WHEN json_valid(meta) THEN json_extract(meta, '$.id_dps') END=?3
                             AND CASE WHEN json_valid(meta) THEN json_extract(meta, '$.tp_amb') END=?4))
         ORDER BY CASE situacao WHEN 'fila' THEN 0 ELSE 1 END LIMIT 1",
        params![prestador, p.id, p.id_dps, p.tp_amb], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).optional()?;
    if let Some((situacao, xml, meta)) = existente {
        if situacao == "fila" && xml == assinado {
            return Ok(serde_json::from_str(&meta)?);
        }
        return Err(Erro::valor("Já existe uma DPS com esta identidade. A DPS original foi preservada."));
    }
    let caminho = cadastro::last_dps_file(prestador, Some(&exc.tp_amb));
    let numero = numero_da_dps(&p.n_dps)?;
    cadastro::consumir_dps_livre_em(&tx, prestador, &p.tp_amb, cadastro::numero_da_serie(&p.serie)?, numero)?;
    inserir_pendente(&tx, prestador, &p, "fila", &assinado, &exc.shadow_config)?;
    banco::reservar_contador_em(&tx, &caminho, numero)?;
    tx.commit()?;
    Ok(p)
}

pub(crate) fn preparar_pendente(
    prestador: &str, tomador: &str, servico: &str, tomador_nome: &str,
    valor: &str, exc: &Pendencia, subst: &Value,
) -> Res<(PendenteInfo, Vec<u8>)> {
    let assinado = STANDARD
        .decode(exc.signed_xml.as_bytes())
        .unwrap_or_default();
    if assinado.is_empty() {
        return Err(Erro::valor(
            "DPS assinada indisponível — não dá para enfileirar este envio.",
        ));
    }
    let n = numero_da_dps(&exc.n_dps)?;
    let id = format!("{}_{}_{n:09}", exc.tp_amb, exc.serie);
    let campo = |nome: &str| {
        subst
            .get(nome)
            .filter(|v| !v.is_null() && v.as_str() != Some(""))
            .map(texto_py)
            .unwrap_or_default()
    };
    let p = PendenteInfo {
        id: id.clone(),
        tomador: only_doc(tomador),
        tomador_nome: tomador_nome.to_string(),
        grupo: cadastro::get_tomador_grupo(prestador, tomador)?,
        servico: servico.to_string(),
        n_dps: n.to_string(),
        serie: exc.serie.clone(),
        id_dps: exc.id_dps.clone(),
        tp_amb: exc.tp_amb.clone(),
        valor: valor.to_string(),
        criado_em: agora_s(),
        ultima_tentativa: String::new(),
        ultimo_erro: exc.mensagem.clone(),
        chave: exc.chave.clone(),
        subst_chave: campo("chave"),
        subst_cmotivo: campo("cMotivo"),
        subst_xmotivo: campo("xMotivo"),
        cert: exc.cert.clone(),
        reservada: false,
        nunca_chegou: exc.nunca_chegou,
    };
    Ok((p, assinado))
}

/// Guarda a DPS ASSINADA que o usuário optou por descartar — FORA da fila (não é reenviada, o
/// número não é reservado). Existe porque, num timeout, o programa não sabe se a SEFIN processou
/// o envio: se processou, a única forma de recuperar a nota depois é consultar pelo idDps.
/// Melhor esforço: nunca falha.
pub fn arquivar_dps_descartada(
    prestador: &str,
    exc: &Pendencia,
    tomador: &str,
    tomador_nome: &str,
) -> bool {
    let arquivar = || -> Res<bool> {
        let assinado = STANDARD
            .decode(exc.signed_xml.as_bytes())
            .unwrap_or_default();
        if assinado.is_empty() {
            return Ok(false);
        }
        let n = numero_da_dps(&exc.n_dps)?;
        let id = format!("{}_{}_{n:09}", exc.tp_amb, exc.serie);
        let meta = json!({
            "id": id, "n_dps": n.to_string(), "serie": exc.serie, "id_dps": exc.id_dps, "tp_amb": exc.tp_amb,
            "tomador": only_doc(tomador), "tomador_nome": tomador_nome, "descartado_em": agora_s(), "motivo": exc.mensagem,
        });
        let con = banco::conn()?;
        con.execute(
            "INSERT INTO pendente (prestador,id,situacao,meta,xml,config) VALUES (?1,?2,'descartada',?3,?4,?5)
             ON CONFLICT(prestador,id,situacao) DO NOTHING",
            params![prestador, id, jsonpy::dumps(&meta, jsonpy::Formato::UTF8), assinado, exc.shadow_config],
        )?;
        Ok(true)
    };
    arquivar().unwrap_or(false)
}

pub fn list_pendentes(prestador: &str) -> Res<Vec<PendenteInfo>> {
    list_pendentes_na(prestador, "fila")
}

pub(crate) fn list_pendentes_na(prestador: &str, situacao: &str) -> Res<Vec<PendenteInfo>> {
    if prestador.is_empty() {
        return Ok(Vec::new());
    }
    let con = banco::conn()?;
    let mut st = con.prepare(
        "SELECT id, meta FROM pendente WHERE prestador=?1 AND situacao=?2 ORDER BY id",
    )?;
    let linhas = st
        .query_map(params![prestador, situacao], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::new();
    for (id, meta) in linhas {
        // metadado estragado não derruba a fila
        let lido = serde_json::from_str::<Value>(&meta).ok().and_then(|v| {
            let m = v.as_object()?;
            m.get("id")?;
            let texto: Map<String, Value> = m
                .iter()
                .map(|(k, x)| {
                    let valor = if matches!(k.as_str(), "reservada" | "nunca_chegou") {
                        x.clone()
                    } else {
                        Value::String(texto_py(x))
                    };
                    (k.clone(), valor)
                })
                .collect();
            serde_json::from_value::<PendenteInfo>(Value::Object(texto)).ok()
        });
        out.push(lido.unwrap_or_else(|| PendenteInfo {
            id,
            ultimo_erro: "metadado ilegível".into(),
            ..Default::default()
        }));
    }
    Ok(out)
}

pub fn count_pendentes(prestador: &str) -> Res<i64> {
    if prestador.is_empty() {
        return Ok(0);
    }
    let con = banco::conn()?;
    Ok(con.query_row(
        "SELECT count(*) FROM pendente WHERE prestador=?1 AND situacao='fila'",
        [prestador],
        |r| r.get(0),
    )?)
}

/// A DPS assinada de um envio da fila (vazio se ele não está mais lá).
pub fn pendente_xml(prestador: &str, id: &str) -> Res<Vec<u8>> {
    let con = banco::conn()?;
    Ok(con
        .query_row(
            "SELECT xml FROM pendente WHERE prestador=?1 AND id=?2
               AND situacao IN ('fila','cancelada','cancelada_conferir')
             ORDER BY CASE situacao WHEN 'fila' THEN 0 WHEN 'cancelada_conferir' THEN 1 ELSE 2 END LIMIT 1",
            params![prestador, id],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .optional()?
        .unwrap_or_default())
}

const CANCELADA_CONFERIR: &str = "cancelada_conferir";

/// Histórico de cancelamentos locais, separado da fila de reenvio.
pub(crate) fn list_envios_cancelados(prestador: &str, ini: &str, fim: &str, ambiente: &str) -> Res<Vec<Value>> {
    if prestador.is_empty() {
        return Ok(Vec::new());
    }
    let con = banco::conn()?;
    let mut st = con.prepare(
        "WITH envios AS (
            SELECT id, situacao, CASE WHEN json_valid(meta) THEN meta END AS dados
            FROM pendente
            WHERE prestador=?1 AND situacao IN ('cancelada','cancelada_conferir')
         )
         SELECT situacao, dados FROM envios
         WHERE dados IS NOT NULL
           AND (situacao='cancelada_conferir'
                OR ((?2='' OR substr(dados ->> '$.criado_em', 1, 10)>=?2)
                    AND (?3='' OR substr(dados ->> '$.criado_em', 1, 10)<=?3)))
           AND (?4='' OR dados ->> '$.tp_amb'=?4)
         ORDER BY (situacao='cancelada_conferir') DESC, dados ->> '$.criado_em' DESC, id DESC",
    )?;
    let linhas = st.query_map(params![prestador, ini, fim, ambiente], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut saida = Vec::new();
    for linha in linhas {
        let (estado, meta) = linha?;
        if let Ok(p) = serde_json::from_str::<PendenteInfo>(&meta) {
            let mut item = serde_json::to_value(p)?;
            item["situacao_envio"] = json!(estado);
            saida.push(item);
        }
    }
    Ok(saida)
}

fn ler_envio(prestador: &str, id: &str, situacao: &str) -> Res<Option<PendenteInfo>> {
    let meta: Option<String> = banco::conn()?.query_row(
        "SELECT meta FROM pendente WHERE prestador=?1 AND id=?2 AND situacao=?3",
        params![prestador, id, situacao],
        |r| r.get(0),
    ).optional()?;
    meta.map(|m| serde_json::from_str(&m).map_err(Erro::from)).transpose()
}

fn consultar_envio_para_cancelamento(
    prestador: &str, p: &PendenteInfo, situacao: &str,
    trava: &std::sync::MutexGuard<'static, ()>,
) -> Res<Value> {
    let cert = if p.cert.is_empty() { cadastro::active_cert(prestador)? } else { p.cert.clone() };
    recuperar_ou_transmitir_pendente(prestador, p, &cert, situacao, ModoReenvio::ConferirCancelamento, trava)
}

/// Cancela o envio local após a conferência ou após confirmação explícita de uma consulta inconclusiva.
pub fn cancelar_pendente(prestador: &str, p: &PendenteInfo, forcar: bool) -> Res<Value> {
    let trava = travar();
    let Some(atual) = ler_envio(prestador, &p.id, "fila")? else {
        return Ok(json!({"ja_enviada": true}));
    };
    let destino = if atual.nunca_chegou && atual.chave.is_empty() {
        // Nenhuma tentativa chegou à SEFIN: não há o que conferir lá.
        "cancelada"
    } else if forcar && atual.chave.is_empty() {
        CANCELADA_CONFERIR
    } else {
        match consultar_envio_para_cancelamento(prestador, &atual, "fila", &trava) {
            Ok(nota) => return Ok(json!({"situacao": "aprovada", "nota": nota})),
            Err(e) if e.tipo == "DpsNaoLocalizada" => "cancelada",
            Err(e) => {
                // A chave pode ter sido gravada pela própria conferência, mesmo sem o XML.
                let aceita = ler_envio(prestador, &p.id, "fila")?
                    .is_some_and(|registro| !registro.chave.trim().is_empty());
                if aceita {
                    return Err(Erro::novo("DpsJaAutorizada", format!(
                        "A SEFIN já retornou a chave desta DPS. O XML ainda precisa ser recuperado. {e}"
                    )));
                }
                return Ok(json!({"situacao": "consulta_inconclusiva", "motivo": e.msg}));
            }
        }
    };
    // "cancelada" = a SEFIN não tem a DPS (conferido ou nunca chegou): o número volta.
    let devolvido = concluir_e_devolver_se(prestador, &p.id, "fila", destino, &Value::Null, destino == "cancelada")?;
    Ok(json!({"situacao": destino, "reaproveitado": devolvido}))
}

/// Confere somente DPS retiradas da fila. Este caminho faz consultas e pode recuperar o XML.
pub fn conferir_status_cancelado(prestador: &str, id: &str) -> Res<Value> {
    let trava = travar();
    let Some(atual) = ler_envio(prestador, id, CANCELADA_CONFERIR)? else {
        return Ok(json!({"situacao": "atualizar"}));
    };
    match consultar_envio_para_cancelamento(prestador, &atual, CANCELADA_CONFERIR, &trava) {
        Ok(nota) => Ok(json!({"situacao": "aprovada", "nota": nota})),
        Err(e) if e.tipo == "DpsNaoLocalizada" => {
            let devolvido = concluir_operacao_e_devolver(prestador, id, CANCELADA_CONFERIR, "cancelada", &Value::Null)?;
            Ok(json!({"situacao": "cancelada", "reaproveitado": devolvido}))
        }
        Err(e) => {
            if ler_envio(prestador, id, CANCELADA_CONFERIR)?
                .is_some_and(|registro| !registro.chave.trim().is_empty())
            {
                return Ok(json!({"situacao": "aprovada_sem_xml", "motivo": e.msg}));
            }
            Err(e)
        }
    }
}

fn marcar_falha(prestador: &str, p: &mut PendenteInfo, erro: &str, situacao: &str) {
    p.ultima_tentativa = agora_s();
    p.ultimo_erro = erro.to_string();
    let _ = gravar_meta(prestador, p, situacao); // anotar a falha não pode esconder a falha em si
}

/// Reenvia uma DPS da fila usando o XML ASSINADO + a config final guardados na hora do
/// enfileiramento (payload → envio → XML oficial; sem remontar nem reassinar).
///
/// À prova de duplicidade (E0014):
/// - chave já conhecida → NÃO retransmite; só conclui o download do XML oficial;
/// - rejeição E0014 no envio (a SEFIN processou uma tentativa anterior) → recupera a chave via
///   GET /dps/{id} e conclui o download;
/// - 2xx → a chave é gravada ANTES do download: se o download falhar, a próxima tentativa vira
///   só download.
/// Sucesso remove da fila. Indisponibilidade volta como pendência (fica na fila); outras
/// rejeições 4xx voltam como rejeição (o usuário decide cancelar).
pub fn reenviar_pendente(prestador: &str, p: &PendenteInfo, cert: &str) -> Res<Value> {
    entregar_pendente(prestador, p, cert, "fila", ModoReenvio::Manual)
}

pub(crate) fn reenviar_pendente_automaticamente(prestador: &str, p: &PendenteInfo, cert: &str) -> Res<Value> {
    entregar_pendente(prestador, p, cert, "fila", ModoReenvio::Automatico)
}

/// Retoma substituições interrompidas com consultas e downloads. O POST fica no reenvio manual.
pub(crate) fn recuperar_substituicoes_enfileiradas(prestador: &str, ambiente: Option<&str>) -> Res<usize> {
    let mut recuperadas = 0;
    for p in list_pendentes(prestador)? {
        if p.subst_chave.is_empty() || ambiente.is_some_and(|amb| amb != p.tp_amb) {
            continue;
        }
        let cert = if p.cert.is_empty() { cadastro::active_cert(prestador)? } else { p.cert.clone() };
        match entregar_pendente(prestador, &p, &cert, "fila", ModoReenvio::Conferir) {
            Ok(_) => recuperadas += 1,
            Err(e) if e.tipo == "DpsNaoLocalizada" => {}
            Err(e) => {
                registro::aviso("cofre", &format!("Substituição ainda pendente na fila: {e}"));
                break;
            }
        }
    }
    Ok(recuperadas)
}

pub(crate) fn entregar_pendente_do_lote(
    prestador: &str, p: &PendenteInfo, so_conferir: bool,
) -> Res<Value> {
    let modo = if so_conferir { ModoReenvio::Conferir } else { ModoReenvio::Manual };
    entregar_pendente(prestador, p, &p.cert, "lote", modo)
}

enum ModoReenvio {
    Manual,
    Automatico,
    Conferir,
    ConferirCancelamento,
}

fn entregar_pendente(
    prestador: &str, p: &PendenteInfo, cert: &str, situacao: &str, modo: ModoReenvio,
) -> Res<Value> {
    let mut resultado = {
        let trava = travar();
        recuperar_ou_transmitir_pendente(prestador, p, cert, situacao, modo, &trava)?
    };
    if situacao != "fila" {
        return Ok(resultado);
    }
    let ambiente = resultado["tp_amb"].as_str().unwrap_or_default();
    let tomador = resultado["tomador"].as_str().unwrap_or_default();
    let chave = resultado["chave"].as_str().unwrap_or_default();
    // A fila já foi concluída. O e-mail roda fora da trava de emissão.
    let email = (|| -> Res<Option<Value>> {
        if crate::correio::get_email_settings(prestador)?.auto_para(ambiente) {
            Ok(Some(crate::correio::enviar_nfse_email(prestador, tomador, chave, ambiente)?))
        } else {
            Ok(None)
        }
    })();
    match email {
        Ok(Some(envio)) => resultado["email"] = envio,
        Ok(None) => {}
        Err(e) => {
            crate::registro::aviso("service", &format!("Fila concluiu a NFS-e {chave} mas o e-mail falhou: {e}"));
            resultado["email"] = json!({ "sent": false, "error": e.msg });
        }
    }
    Ok(resultado)
}

fn recuperar_ou_transmitir_pendente(
    prestador: &str, p: &PendenteInfo, cert: &str, situacao: &str, modo: ModoReenvio,
    _trava: &std::sync::MutexGuard<'static, ()>,
) -> Res<Value> {
    let mut p = p.clone();
    let linha: Option<(Vec<u8>, Option<String>, String)> = {
        let con = banco::conn()?;
        con.query_row(
            "SELECT xml, config, meta FROM pendente WHERE prestador=?1 AND id=?2 AND situacao=?3",
            params![prestador, p.id, situacao],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
    };
    let Some((assinado, config_final, meta)) = linha else {
        return Err(Erro::valor("Este envio não está mais na fila."));
    };
    if let Ok(atual) = serde_json::from_str::<PendenteInfo>(&meta)
        && atual.id == p.id
    {
        p = atual;
    }
    // A DPS já está assinada: o reenvio autentica com o mesmo certificado que a assinou.
    let cert = if p.cert.is_empty() {
        cert.to_string()
    } else if cadastro::list_certificados(prestador)?.contains(&p.cert) {
        p.cert.clone()
    } else {
        return Err(Erro::valor(format!(
            "Esta DPS foi assinada com um certificado que não está mais cadastrado ({}). Importe-o de novo em Configurações > Certificado para concluir o envio.",
            p.cert
        )));
    };
    let cert = cert.as_str();
    let config_final = config_final.unwrap_or_default();
    if config_final.is_empty() {
        return Err(Erro::valor(
            "A config da emissão pendente não foi guardada com ela.",
        ));
    }
    for (nome, valor) in [
        ("prestador", prestador),
        ("tomador", p.tomador.as_str()),
        ("cert", cert),
    ] {
        if aparar(valor).is_empty() {
            return Err(Erro::valor(format!(
                "Argumento vazio não permitido: {nome}"
            )));
        }
    }
    let material = cadastro::material_do_prestador(prestador, Some(cert))?
        .ok_or_else(|| Erro::valor(SEM_CERTIFICADO))?;
    let (ns_nfse, ns_ds) = namespaces()?;
    let mut a = Andamento {
        prestador: aparar(prestador).to_string(),
        cert: cert.to_string(),
        cfg: Ini::de_texto(&config_final, true)?,
        config_texto: config_final,
        material,
        sessao: None,
        last_dps: cadastro::ensure_last_dps(prestador, &p.tp_amb)?,
        ns_nfse,
        ns_ds,
        registro: Registro::novo(),
        numero_atual: None,
        operacao: None,
        recuperada_e0014: false,
    };
    let antiga = only_chave(&a.cfg.val("subst", "chSubstda", &p.subst_chave));
    let conferir_lote = situacao == "lote" && matches!(modo, ModoReenvio::Conferir);
    let conferir_cancelamento = matches!(modo, ModoReenvio::ConferirCancelamento);
    let so_conferir = conferir_cancelamento || matches!(modo, ModoReenvio::Conferir)
        || matches!(modo, ModoReenvio::Automatico) && !antiga.is_empty();
    let mut iniciou_post = false;
    // A SEFIN respondeu nesta chamada que a DPS não existe lá (E2404).
    let mut ausencia_confirmada = false;
    let (oficial, chave) = {
        let feito = (|| -> Res<(Value, String)> {
            let mut chave = aparar(&p.chave).to_string();
            if chave.is_empty() && p.nunca_chegou {
                // Nenhuma tentativa chegou à SEFIN: ela não pode ter esta DPS, nem precisa ser
                // consultada.
                if so_conferir {
                    return Err(Erro::novo("DpsNaoLocalizada", "A DPS não chegou a ser enviada à SEFIN."));
                }
            } else if chave.is_empty() && (so_conferir || p.reservada || !antiga.is_empty()) {
                let consulta = a.consultar_dps(&p.id_dps, &p.tp_amb, crate::leiaute::dps_no_novo(&assinado))?;
                if sucesso(&consulta) {
                    let encontrada = chave_da_resposta(&consulta["body"]);
                    if chave_nfse_completa(&encontrada) {
                        chave = encontrada;
                    }
                }
                // Um 404 genérico pode vir de uma rota incorreta. Para retirar uma DPS de
                // lote e eventualmente reaproveitar o número, exija a resposta da SEFIN.
                let status = consulta["status_code"].as_i64();
                let ausencia_explicita = codigos_erro(&consulta["body"]).iter().any(|c| c == "E2404");
                ausencia_confirmada = status == Some(404) && ausencia_explicita;
                let nao_localizada = status == Some(404)
                    && (!(conferir_lote || conferir_cancelamento) || ausencia_explicita);
                if chave.is_empty() && nao_localizada {
                    if so_conferir {
                        return Err(Erro::novo("DpsNaoLocalizada", "A SEFIN não localizou a DPS."));
                    }
                    // Reenvio manual: a tentativa continua usando a mesma DPS assinada.
                } else if chave.is_empty() {
                    let detalhe = match status {
                        Some(403) => "HTTP 403, acesso negado".to_string(),
                        Some(codigo) => format!("HTTP {codigo}"),
                        None => "resposta sem código HTTP".to_string(),
                    };
                    return Err(Erro::novo("DpsConsultaInconclusiva",
                        format!("A consulta da DPS na SEFIN ficou inconclusiva ({detalhe})."),
                    ).com_dados(json!({"status_code": status})));
                }
            }
            if chave.is_empty() {
                a.registro.evento(
                    "payload",
                    "enviando xml assinado para payload_builder",
                    json!({}),
                );
                let payload_b64 = gzip_b64(&assinado);
                a.registro.evento(
                    "payload",
                    "json do payload montado e validado localmente",
                    json!({ "payload_path": "", "dpsXmlGZipB64_len": payload_b64.len() }),
                );
                // Invalida o resultado do POST anterior antes de tentar outro. Uma
                // interrupção durante este envio deixa a DPS com resultado desconhecido.
                let antes_nunca_chegou = p.nunca_chegou;
                p.ultima_tentativa = agora_s();
                p.ultimo_erro.clear();
                p.nunca_chegou = false;
                gravar_meta(prestador, &p, situacao)?;
                iniciou_post = true;
                // A SEFIN não tem esta DPS: nenhuma tentativa anterior chegou, ou ela acabou
                // de confirmar a ausência. Uma recusa agora é a palavra final.
                let sem_tentativa_anterior = antes_nunca_chegou || ausencia_confirmada;
                let enviado = a
                    .enviar_ou_classificar(&payload_b64, &p.n_dps, &p.serie, &p.id_dps, &assinado)
                    .map_err(|e| registrar_leiaute_pedido(&p.tp_amb, &assinado, e));
                match enviado {
                    Ok(r) => chave = chave_da_resposta(r.get("body").unwrap_or(&Value::Null)),
                    Err(e)
                        if e.tipo == "EmissionRejected"
                            && codigos_erro(e.dado("body")).iter().any(|c| c == "E0014") =>
                    {
                        // E0014: esta DPS JÁ virou NFS-e numa tentativa anterior (ex.: timeout
                        // depois do aceite). Recupera a chave pelo idDps e vai para o download.
                        let consulta = a.consultar_dps(&p.id_dps, &p.tp_amb, crate::leiaute::dps_no_novo(&assinado))?;
                        chave = chave_da_resposta(consulta.get("body").unwrap_or(&Value::Null));
                        if chave.is_empty() {
                            return Err(Erro::valor(format!(
                                "A SEFIN informa que esta DPS já gerou NFS-e (E0014), mas a consulta GET /dps não devolveu a chave \
                                 (HTTP {}).",
                                consulta
                                    .get("status_code")
                                    .map(texto_py)
                                    .unwrap_or_else(|| "None".into())
                            )));
                        }
                    }
                    Err(e) if sem_tentativa_anterior && recusa_sem_processamento(&e) => {
                        if situacao != "fila" {
                            // O lote tira a DPS da fila dele e devolve o número na mesma
                            // transação em que registra a falha da linha.
                            return Err(com_dado(e, "dps_nao_processada", json!(true)));
                        }
                        let dados = if e.dado("status_code").as_i64() == Some(403) {
                            json!({"status_code": 403})
                        } else {
                            json!(e.dados)
                        };
                        let devolvido = concluir_operacao_e_devolver(
                            prestador, &p.id, situacao, "rejeitada", &json!({"msg": e.msg, "dados": dados}),
                        )?;
                        return Err(numero_devolvido(e, &p.n_dps, devolvido));
                    }
                    // A recusa não esclarece uma tentativa anterior que pode ter chegado: o
                    // número fica com a DPS.
                    Err(e) if situacao == "fila" && (!antiga.is_empty() || p.reservada) && rejeicao_definitiva(&e) => {
                        concluir_operacao(prestador, &p.id, situacao, "rejeitada", &json!({"msg":e.msg,"dados":e.dados}))?;
                        return Err(e);
                    }
                    Err(e) => {
                        p.nunca_chegou = antes_nunca_chegou && envio_nao_chegou(&e);
                        return Err(e);
                    }
                }
            }
            // Nota ACEITA na SEFIN: persiste a chave ANTES do download — se ele falhar, a próxima
            // tentativa NÃO retransmite (senão daria E0014 de novo).
            if !chave.is_empty() && chave != p.chave {
                p.chave = chave.clone();
                gravar_meta(prestador, &p, situacao)?;
            }
            let oficial = a.receber_nota(
                &json!({ "chaveAcesso": chave }), &p.id_dps, &antiga,
                (p.reservada || conferir_lote || conferir_cancelamento).then_some(&assinado),
            )?;
            // o contador já foi reservado no enfileiramento; a atualização nunca regride
            a.avancar_numeracao(numero_da_dps(&p.n_dps)?)?;
            Ok((oficial, chave))
        })();
        match feito {
            Ok(x) => x,
            // A nota com a chave obtida não é desta DPS: a SEFIN tem outra DPS com este número
            // (o idDps é único lá), então esta nunca virou nota. Sai da fila como recusada; o
            // número continua gasto pela outra nota. No lote, a recusa vai para a linha.
            Err(e) if e.tipo == "DpsDivergente" && !conferir_cancelamento => {
                let erro = numero_de_outra_nota(&p.n_dps);
                if situacao == "fila" {
                    concluir_operacao(prestador, &p.id, situacao, "rejeitada", &json!({"msg": erro.msg, "dados": erro.dados}))?;
                }
                return Err(erro);
            }
            Err(e) => {
                // A falha de uma consulta não muda o que sabemos sobre o último POST.
                if iniciou_post {
                    marcar_falha(prestador, &mut p, &e.msg, situacao);
                }
                return Err(e);
            }
        }
    };
    // A fila só sai depois de o Cofre refletir o aceite ou de a pendência estar salva no dados.db.
    let subst_pendente = !antiga.is_empty() && !concluir_substituicao(prestador, &antiga, &chave)?;
    {
        let mut con = banco::conn()?;
        let tx = con.transaction()?;
        if situacao == "lote" {
            tx.execute(
                "UPDATE lote_envio SET estado='emitida', resultado=?4
                 WHERE prestador=?1 AND ambiente=?2 AND estado IN ('fila','conferir','enviando')
                   AND json_valid(resultado) AND resultado ->> '$.fila.id'=?3",
                params![prestador, p.tp_amb, p.id, json!({
                    "chave": chave, "tp_amb": p.tp_amb, "official_nfse": oficial
                }).to_string()],
            )?;
        }
        concluir_operacao_em(&tx, prestador, &p.id, situacao, "emitida", &json!({"official_nfse":oficial,"log_path":a.registro.caminho(),"subst_cofre_pendente":subst_pendente}))?;
        if situacao == "lote" {
            crate::lotes::liberar_execucoes_concluidas(&tx, prestador)?;
        }
        tx.commit()?;
    }
    let mut resultado = json!({ "official_nfse": oficial, "log_path": a.registro.caminho(), "chave": chave, "tp_amb": p.tp_amb, "tomador": p.tomador });
    if subst_pendente {
        resultado["subst_cofre_pendente"] = json!(true);
    }
    Ok(resultado)
}

// --------------------------------------------------------------------------------------------- //
// Substituição de NFS-e (grupo DPS/infDPS/subst)
// --------------------------------------------------------------------------------------------- //
// A substituição NÃO é um evento transmitido à parte: é uma EMISSÃO normal de DPS que carrega o
// grupo <subst> (chave da nota antiga + motivo). Ao aceitar, a SEFIN gera a NFS-e substituta E
// registra sozinha o evento e105102 na nota antiga.
pub const SUBST_MOTIVOS: [(&str, &str); 6] = [
    ("01", "Desenquadramento de NFS-e do Simples Nacional"),
    ("02", "Enquadramento de NFS-e no Simples Nacional"),
    ("03", "Inclusão Retroativa de Imunidade/Isenção"),
    ("04", "Exclusão Retroativa de Imunidade/Isenção"),
    ("05", "Rejeição da NFS-e pelo tomador/intermediário"),
    ("99", "Outros"),
];

/// Campos que a SEFIN NÃO permite alterar numa substituição (rejeição E0060): data de
/// competência, subitem da lista nacional, código complementar municipal e local da prestação.
/// Lidos da NFS-e substituída para serem FORÇADOS na emissão substituta. Vazio se o XML não
/// puder ser lido.
pub fn subst_campos_imutaveis(xml_bytes: &[u8]) -> Vec<(String, String)> {
    let Ok(raiz) = xml::ler(xml_bytes) else {
        return Vec::new();
    };
    let Some(inf) = raiz
        .achar_caminho(&["infNFSe", "DPS", "infDPS"])
        .or_else(|| raiz.achar("infDPS"))
    else {
        return Vec::new();
    };
    let serv = inf.achar("serv");
    let t = |el: Option<&xml::Elemento>, caminho: &[&str]| {
        el.and_then(|e| e.achar_caminho(caminho))
            .map(|a| aparar(a.texto_inicial()).to_string())
            .unwrap_or_default()
    };
    let d_compet = t(Some(inf), &["dCompet"]);
    // dCompet é obrigatório na DPS: se não veio, a leitura não achou a estrutura esperada.
    if d_compet.is_empty() {
        return Vec::new();
    }
    vec![
        ("dCompet".into(), d_compet),
        (
            "cLocPrestacao".into(),
            t(serv, &["locPrest", "cLocPrestacao"]),
        ),
        ("cTribNac".into(), t(serv, &["cServ", "cTribNac"])),
        ("cTribMun".into(), t(serv, &["cServ", "cTribMun"])),
    ]
}

/// Valores forçados que acrescentam o grupo <subst> à emissão. Com `imutaveis`, FORÇA na nota
/// substituta os campos que a SEFIN não deixa mudar (E0060) — inclusive removendo cTribMun se a
/// nota original não o tinha (valor vazio some da config final).
pub fn subst_overrides(
    chave: &str,
    c_motivo: &str,
    x_motivo: &str,
    imutaveis: &[(String, String)],
) -> Res<Forcados> {
    if !SUBST_MOTIVOS.iter().any(|(c, _)| *c == c_motivo) {
        return Err(Erro::valor(format!(
            "Motivo de substituição inválido: {}.",
            pyfmt::repr(c_motivo)
        )));
    }
    let mut f: Forcados = Vec::new();
    config_dps::forcar(&mut f, "subst", "chSubstda", &only_chave(chave));
    config_dps::forcar(&mut f, "subst", "cMotivo", c_motivo);
    if !aparar(x_motivo).is_empty() {
        config_dps::forcar(&mut f, "subst", "xMotivo", aparar(x_motivo));
    }
    let de = |nome: &str| {
        imutaveis
            .iter()
            .find(|(k, _)| k == nome)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    };
    if !de("dCompet").is_empty() {
        config_dps::forcar(&mut f, "dps", "dCompet", de("dCompet"));
        config_dps::forcar(
            &mut f,
            "serv.locPrest",
            "cLocPrestacao",
            de("cLocPrestacao"),
        );
        config_dps::forcar(&mut f, "serv.cServ", "cTribNac", de("cTribNac"));
        config_dps::forcar(&mut f, "serv.cServ", "cTribMun", de("cTribMun"));
    }
    Ok(f)
}

/// Todos os vínculos de substituição: (chave antiga, chave nova).
pub fn subst_pairs(prestador: &str) -> Res<Vec<(String, String)>> {
    Ok(cofre::pares_substituicao(prestador)?
        .into_iter()
        .filter(|(_, n)| !n.is_empty() && n != "?")
        .collect())
}

/// Registra que `chave_antiga` foi substituída por `chave_nova`: no banco de notas ela passa a
/// constar cancelada e apontando para a substituta. Idempotente.
pub fn marcar_substituida(prestador: &str, chave_antiga: &str, chave_nova: &str) -> Res<()> {
    cofre::marcar_substituida(prestador, chave_antiga, chave_nova)
}

/// Busca a NFS-e na SEFIN: (ambiente, chave) -> registro da resposta. Nos testes, respostas
/// prontas; no programa, `GET /nfse/{chave}` com o certificado do prestador.
pub type BuscarNfse<'a> = &'a dyn Fn(&str, &str) -> Res<Value>;

fn falha_da_nota(msg: impl Into<String>) -> Erro {
    Erro::valor(msg).com_dados(json!({"falha_da_nota": true}))
}

/// O XML guardado de uma nota não abre (ou sumiu): busca de novo a NFS-e autorizada na SEFIN pela
/// chave e troca a cópia do Cofre. A SEFIN entrega a nota a quem aparece nela como prestador,
/// tomador ou intermediário, com o certificado desse participante: vale para emitidas e
/// recebidas. Nada é transmitido nem alterado na SEFIN.
pub fn rebuscar_nfse(dono: &str, nota_id: i64, buscar: Option<BuscarNfse>) -> Res<Value> {
    let Some(nota) = cofre::nota_por_id(nota_id)? else {
        return Err(falha_da_nota("Esta nota não está mais no banco de notas."));
    };
    // Antes de ir à SEFIN: a nota precisa ser deste prestador (o certificado é o dele).
    if cofre::nota_por_chave(dono, &nota.chave)?.map(|n| n.id) != Some(nota_id) {
        return Err(Erro::valor("Esta nota pertence a outro prestador."));
    }
    if cadastro::ambiente_rotulo(&nota.amb).is_none() {
        return Err(falha_da_nota("O ambiente desta nota não está no banco de notas."));
    }
    let chave = only_chave(&nota.chave);
    if chave.chars().count() != 50 {
        return Err(falha_da_nota("A chave de acesso desta nota está incompleta no banco de notas."));
    }
    let resposta = match buscar {
        Some(f) => f(&nota.amb, &chave)?,
        None => {
            let Some(material) = material_do_certificado(dono, "")? else {
                return Err(Erro::valor(SEM_CERTIFICADO));
            };
            // O XML guardado não abre: o leiaute da nota é desconhecido.
            let sessao = Sessao::nova(Some(&material), Tempo::igual(TEMPO_SEFIN), IDENTIFICACAO, false)?;
            let mut resposta = Value::Null;
            for base in rotas_de_consulta(&nota.amb, None)? {
                resposta = sessao
                    .get(
                        &format!("{base}/nfse/{chave}"),
                        &[("Accept", "application/json, application/xml, text/xml, */*")],
                    )?
                    .registro();
                if resposta.get("status_code").and_then(Value::as_i64) != Some(404) {
                    break;
                }
            }
            resposta
        }
    };
    if !sucesso(&resposta) {
        let status = resposta.get("status_code").and_then(Value::as_i64).unwrap_or(0);
        let corpo = resposta.get("body").cloned().unwrap_or(Value::Null);
        let msg = match status {
            404 | 403 => format!(
                "A SEFIN não entregou esta NFS-e (HTTP {status}). Ela só é entregue ao prestador, ao tomador ou ao intermediário da nota, com o certificado deles. {}",
                resumo_do_corpo(&corpo)
            ),
            429 => "A SEFIN limitou as requisições (HTTP 429). Aguarde e tente novamente.".into(),
            s if s >= 500 || s == 0 => format!("SEFIN indisponível (HTTP {status}). Tente novamente mais tarde."),
            _ => format!("A SEFIN recusou a busca (HTTP {status}): {}", resumo_do_corpo(&corpo)),
        };
        return Err(if status == 404 { falha_da_nota(msg) } else { Erro::valor(msg) });
    }
    let xml_bytes = xml_da_resposta(resposta.get("body").unwrap_or(&Value::Null))
        .map_err(|e| falha_da_nota(e.msg))?;
    let feito = cofre::trocar_xml_ilegivel(dono, nota_id, &xml_bytes)?;
    if feito == "trocado" {
        crate::registro::info(
            "cofre",
            &format!("XML da NFS-e {chave} buscado de novo na SEFIN e trocado no Cofre."),
        );
    }
    Ok(json!({ "resultado": feito, "chave": chave }))
}

/// Depois do aceite da substituta: true = o Cofre já mostra a antiga como substituída; false =
/// a atualização do Cofre ficou pendente (ver `cofre::concluir_substituicao`).
pub fn concluir_substituicao(prestador: &str, chave_antiga: &str, chave_nova: &str) -> Res<bool> {
    cofre::concluir_substituicao(prestador, chave_antiga, chave_nova)
}

// --------------------------------------------------------------------------------------------- //
// Estorno / cancelamento de NFS-e (evento e101101)
// --------------------------------------------------------------------------------------------- //
pub const TIPO_EVENTO_CANCELAMENTO: &str = "101101";
/// Código de justificativa de cancelamento.
pub const CANC_MOTIVOS: [(&str, &str); 3] = [
    ("1", "Erro na Emissão"),
    ("2", "Serviço não Prestado"),
    ("9", "Outros"),
];

/// Ambiente REAL (tpAmb: 1 = produção, 2 = homologação) de uma NFS-e guardada, lido do que o
/// banco de notas tirou do XML (a chave de acesso NÃO carrega o tpAmb). "" se não achar.
pub fn ambiente_from_xml(chave: &str, prestador: &str) -> Res<String> {
    let chave = only_chave(chave);
    if chave.is_empty() || prestador.is_empty() {
        return Ok(String::new());
    }
    Ok(cofre::nota_por_chave(prestador, &chave)?
        .map(|n| n.amb)
        .filter(|a| cadastro::ambiente_rotulo(a).is_some())
        .unwrap_or_default())
}

/// Prazo para cancelamento DIRETO pelo emitente: 15º dia do mês seguinte ao da emissão. Cada
/// município pode ter regra própria e a SEFIN valida no envio — esta é uma verificação prévia.
pub fn cancelamento_limite(data_de_emissao: Option<NaiveDate>) -> Option<NaiveDate> {
    let d = data_de_emissao?;
    let (ano, mes) = if d.month() == 12 {
        (d.year() + 1, 1)
    } else {
        (d.year(), d.month() + 1)
    };
    NaiveDate::from_ymd_opt(ano, mes, 15)
}

/// (pode cancelar?, data limite). Sem data de emissão, deixa tentar (a SEFIN valida).
pub fn cancelamento_status(data_de_emissao: Option<NaiveDate>) -> (bool, Option<NaiveDate>) {
    match cancelamento_limite(data_de_emissao) {
        None => (true, None),
        Some(limite) => (chrono::Local::now().date_naive() <= limite, Some(limite)),
    }
}

/// Monta o XML (não assinado) do evento de cancelamento. Devolve (XML, Id). O Id é "PRE" + chave
/// (50) + tipo do evento (6).
pub fn montar_cancelamento(
    ns_nfse: &str,
    chave: &str,
    tp_amb: &str,
    autor_doc: &str,
    autor_e_cnpj: bool,
    c_motivo: &str,
    x_motivo: &str,
    ver_aplic: &str,
    versao: &str,
    quando: &str,
) -> Res<(Vec<u8>, String)> {
    let chave = only_chave(chave);
    if chave.chars().count() != 50 {
        return Err(Erro::valor(format!(
            "Chave de acesso deve ter 50 caracteres para o evento: {}",
            pyfmt::repr(&chave)
        )));
    }
    let id = format!("PRE{chave}{TIPO_EVENTO_CANCELAMENTO}");
    if !CANC_MOTIVOS.iter().any(|(c, _)| *c == c_motivo) {
        return Err(Erro::valor(format!(
            "Código de motivo inválido: {}. Use 1, 2 ou 9.",
            pyfmt::repr(c_motivo)
        )));
    }
    let x_motivo = aparar(x_motivo);
    let n = x_motivo.chars().count();
    if n < 15 {
        return Err(Erro::valor(
            "A justificativa (xMotivo) deve ter ao menos 15 caracteres.",
        ));
    }
    if n > 255 {
        return Err(Erro::valor(
            "A justificativa (xMotivo) deve ter no máximo 255 caracteres.",
        ));
    }
    // o CNPJ do autor pode ser ALFANUMÉRICO
    let autor = only_chave(autor_doc);
    if autor_e_cnpj && autor.chars().count() != 14 {
        return Err(Erro::valor(
            "CNPJ do autor do evento deve ter 14 caracteres.",
        ));
    }
    if !autor_e_cnpj && autor.chars().count() != 11 {
        return Err(Erro::valor("CPF do autor do evento deve ter 11 dígitos."));
    }
    let mut raiz = xml::Elemento::novo("pedRegEvento", ns_nfse);
    raiz.definir_attr("versao", versao);
    {
        let inf = raiz.filho("infPedReg");
        inf.definir_attr("Id", &id);
        inf.filho_texto("tpAmb", tp_amb);
        inf.filho_texto("verAplic", ver_aplic);
        inf.filho_texto("dhEvento", quando);
        inf.filho_texto(
            if autor_e_cnpj {
                "CNPJAutor"
            } else {
                "CPFAutor"
            },
            &autor,
        );
        inf.filho_texto("chNFSe", &chave);
        let ev = inf.filho("e101101");
        ev.filho_texto("xDesc", "Cancelamento de NFS-e");
        ev.filho_texto("cMotivo", c_motivo);
        ev.filho_texto("xMotivo", x_motivo);
    }
    Ok((xml::para_bytes(&raiz, true), id))
}

/// O evento de uma nota vai no leiaute novo? Segue a rota da nota (`rota_sefin`): com endereços
/// paralelos, o leiaute da própria nota; com um endereço só, o que a SEFIN aceita no ambiente.
pub fn evento_no_leiaute_novo(tp_amb: &str, nota_nova: Option<bool>) -> Res<bool> {
    Ok(rota_sefin(tp_amb, nota_nova)?.1)
}

/// O leiaute da DPS de uma nota do banco de notas, pelo XML guardado. None: nota ou XML ausente.
fn leiaute_da_nota(prestador: &str, chave: &str) -> Option<bool> {
    let nota = cofre::nota_por_chave(prestador, chave).ok()??;
    crate::leiaute::dps_no_novo(&cofre::xml_da_nota(nota.id).ok()?)
}

/// XSD e versão do evento no leiaute novo (versão 1.02) ou no em vigor (1.01).
/// Devolve (pasta, versão no nome dos arquivos, atributo `versao` do evento).
fn esquemas_do_evento(novo: bool) -> Res<(PathBuf, String, String)> {
    let cfg = Ini::de_arquivo(&caminhos::recurso(&["configs"]).join("paths.ini"), false)?;
    let base = caminhos::normalizar(&caminhos::absoluto(&cfg.val("schemas", "dir", "schemas")));
    let arquivos = cfg.val("schemas", "versao", "1.01");
    if novo {
        let versao = crate::leiaute::versao_dps_do_novo();
        let versao = if versao.is_empty() { arquivos.clone() } else { versao };
        let arquivos = cfg.val("schemas", "versao_arquivos_nt009", &arquivos);
        return Ok((base.join(crate::leiaute::versao_do_novo()?), arquivos, versao));
    }
    Ok((base.join(&arquivos), arquivos.clone(), arquivos))
}

/// O atributo `versao` do pedido de registro de evento no leiaute escolhido.
pub fn versao_do_evento(novo: bool) -> Res<String> {
    Ok(esquemas_do_evento(novo)?.2)
}

/// Confere o pedido de registro de evento contra o XSD do leiaute escolhido.
pub fn validar_evento(xml_bytes: &[u8], novo: bool) -> Res<()> {
    let (pasta, arquivos, _) = esquemas_do_evento(novo)?;
    let apontamentos = crate::xsd::validar(
        &pasta.join(format!("pedRegEvento_v{arquivos}.xsd")),
        xml_bytes,
    )?;
    let msgs: Vec<&str> = apontamentos
        .iter()
        .map(|a| a.mensagem.as_str())
        .filter(|m| !validacao::chave_falso_positivo_oficial(m))
        .collect();
    if msgs.is_empty() {
        Ok(())
    } else {
        Err(Erro::valor(format!(
            "Evento de cancelamento inválido contra o XSD: {}",
            msgs.join("; ")
        )))
    }
}

/// Monta, valida, assina e transmite o evento de cancelamento (e101101). Em caso de HTTP 2xx,
/// guarda o evento no banco de notas e marca a nota como cancelada. `ambiente` é o tpAmb REAL
/// (1/2) da nota; sem ele, vem do banco de notas. NUNCA derivar da chave.
pub fn cancelar_nfse(
    prestador: &str,
    chave: &str,
    c_motivo: &str,
    x_motivo: &str,
    ambiente: &str,
) -> Res<Value> {
    let chave = only_chave(chave);
    let _trava = travar();
    if nota_em_substituicao(&banco::conn()?, prestador, &chave)? {
        return Err(substituicao_pendente("Esta nota tem uma substituição pendente. Confira o envio antes de cancelar."));
    }
    let mut tp_amb = aparar(ambiente).to_string();
    if cadastro::ambiente_rotulo(&tp_amb).is_none() {
        tp_amb = ambiente_from_xml(&chave, prestador)?;
    }
    if cadastro::ambiente_rotulo(&tp_amb).is_none() {
        return Err(Erro::valor(
            "Não foi possível determinar o ambiente (produção/homologação) da NFS-e para o cancelamento.",
        ));
    }
    let (ns_nfse, _) = namespaces()?;
    // A nota emitida no leiaute em vigor é cancelada no endereço e na versão dela; a do leiaute
    // novo, no endereço novo (produção desde 08/12/2026).
    let (base, evento_novo) = rota_sefin(&tp_amb, leiaute_da_nota(prestador, &chave))?;
    let versao = versao_do_evento(evento_novo)?;
    let autor = only_doc(prestador);
    let (xml_bytes, id) = montar_cancelamento(
        &ns_nfse,
        &chave,
        &tp_amb,
        &autor,
        autor.chars().count() == 14,
        c_motivo,
        x_motivo,
        config_dps::EMISSOR,
        &versao,
        &config_dps::agora_iso(),
    )?;
    validar_evento(&xml_bytes, evento_novo)?;
    let Some(material) = material_do_certificado(prestador, "")? else {
        return Err(Erro::valor(SEM_CERTIFICADO));
    };
    let assinado = assinatura::assinar_evento(&xml_bytes, &ns_nfse, &material)?;

    // a chave de acesso leva o CNPJ do emitente, que pode ter letras
    let chave_envio: String = chave
        .to_uppercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    if chave_envio.chars().count() != 50 {
        return Err(Erro::valor(format!(
            "Chave de acesso inválida para registrar evento: {}",
            pyfmt::repr(&chave_envio)
        )));
    }
    let url = format!("{base}/nfse/{chave_envio}/eventos");
    let registro_r = {
        let sessao = Sessao::nova(
            Some(&material),
            Tempo::igual(TEMPO_SEFIN),
            IDENTIFICACAO,
            false,
        )?;
        sessao
            .post_json(
                &url,
                &json!({ "pedidoRegistroEventoXmlGZipB64": gzip_b64(&assinado) }),
                &[("Content-Type", "application/json")],
            )?
            .registro()
    };

    // A PARTIR DAQUI a SEFIN já respondeu. Uma falha ao registrar no banco de notas NÃO pode
    // virar "Falha no estorno": o evento pode ter sido registrado, e o usuário tentaria de novo.
    let ok = sucesso(&registro_r);
    let mut aviso = Value::Null;
    if ok {
        // O evento como a SEFIN o registrou, se veio na resposta; senão, o pedido assinado.
        let mut evento_xml = assinado.clone();
        if let Some(v) = registro_r
            .get("body")
            .and_then(|c| c.get("eventoXmlGZipB64"))
            .filter(|v| !v.is_null() && v.as_str() != Some(""))
        {
            if let Ok(x) = b64_gunzip(&texto_py(v)) {
                evento_xml = x;
            }
        }
        if let Err(e) = cofre::marcar_cancelada(prestador, &chave, Some(&evento_xml)) {
            aviso = json!(format!(
                "Cancelamento ACEITO pela SEFIN, mas o registro no banco de notas falhou: {e}. A NFS-e {chave} pode continuar \
                 aparecendo como ativa — use Sincronizar, no Cofre, para trazer o evento do ADN."
            ));
            registro::erro(
                "service",
                &format!("Falha ao registrar o cancelamento de {chave} no banco de notas: {e}"),
            );
        }
    }
    Ok(json!({
        "ok": ok,
        "aviso": aviso,
        "status_code": registro_r.get("status_code"),
        "reason": registro_r.get("reason"),
        "body": registro_r.get("body"),
        "id": id,
    }))
}

#[cfg(test)]
mod testes_data_emissao {
    use super::*;
    use chrono::TimeZone;

    fn agora() -> chrono::DateTime<chrono::FixedOffset> {
        chrono::FixedOffset::west_opt(3 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 17, 14, 30, 5)
            .unwrap()
    }

    fn com(dh: &str) -> Forcados {
        let mut f = Forcados::new();
        config_dps::forcar(&mut f, "dps", "dCompet", "2026-12-01");
        config_dps::forcar(&mut f, "dps", "dhEmi", dh);
        f
    }

    #[test]
    fn hoje_volta_ao_automatico() {
        let (f, passada) = normalizar_data_emissao_em(&com("2026-12-17"), agora()).unwrap();
        assert!(passada.is_none());
        assert!(f.iter().all(|((_, o), _)| o != "dhEmi"));
        assert!(f.iter().any(|((_, o), _)| o == "dCompet"));
    }

    #[test]
    fn data_passada_ganha_a_hora_atual_e_o_fuso() {
        let (f, passada) = normalizar_data_emissao_em(&com("2026-12-10"), agora()).unwrap();
        assert_eq!(passada, NaiveDate::from_ymd_opt(2026, 12, 10));
        let dh = &f.iter().find(|((_, o), _)| o == "dhEmi").unwrap().1;
        assert_eq!(dh, "2026-12-10T14:30:05-03:00");
        // a competência continua valendo contra a data escolhida (E0015)
        assert!(competencia_validada(&f).is_ok());
    }

    #[test]
    fn data_futura_e_recusada() {
        let e = normalizar_data_emissao_em(&com("2026-12-18"), agora()).unwrap_err();
        assert!(e.to_string().contains("posterior a hoje"));
    }

    #[test]
    fn competencia_depois_da_emissao_e_recusada() {
        let mut f = com("2026-12-05");
        config_dps::forcar(&mut f, "dps", "dCompet", "2026-12-06");
        let (f, _) = normalizar_data_emissao_em(&f, agora()).unwrap();
        let e = competencia_validada(&f).unwrap_err();
        assert!(e.to_string().contains("posterior à data de emissão"));
    }

    #[test]
    fn data_e_hora_completas_seguem_como_vieram() {
        let (f, passada) =
            normalizar_data_emissao_em(&com("2026-11-30T08:00:00-03:00"), agora()).unwrap();
        assert!(passada.is_none());
        let dh = &f.iter().find(|((_, o), _)| o == "dhEmi").unwrap().1;
        assert_eq!(dh, "2026-11-30T08:00:00-03:00");
    }

    #[test]
    fn data_invalida_e_recusada() {
        assert!(normalizar_data_emissao_em(&com("2026-13-40"), agora()).is_err());
    }
}
