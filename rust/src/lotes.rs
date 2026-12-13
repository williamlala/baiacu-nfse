//! Lotes persistidos no banco cifrado. Cada tentativa é registrada antes da rede;
//! resultado incerto nunca volta automaticamente ao estado pronto para emissão.
use crate::erro::{Erro, Res};
use crate::{banco, cadastro, emissao};
use chrono::{Local, NaiveDate};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Mutex;

static ENVIOS: Mutex<()> = Mutex::new(());
const LIMITE_NOME: usize = 30;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Linha {
    pub id: String,
    pub tomador: String,
    pub servico: String,
    pub competencia: String,
    pub form: cadastro::ServicoForm,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub editada: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lote {
    pub id: String,
    pub nome: String,
    pub revisao: i64,
    pub linhas: Vec<Linha>,
}
fn identificador(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
pub fn obter(prestador: &str, id: &str) -> Res<Lote> {
    let texto: String = banco::conn()?.query_row(
        "SELECT documento FROM lote WHERE prestador=?1 AND id=?2",
        params![prestador, id],
        |r| r.get(0),
    )?;
    Ok(serde_json::from_str(&texto)?)
}
fn ambiente_valido(prestador: &str, ambiente: &str) -> Res<()> {
    if cadastro::ambiente_rotulo(ambiente).is_none()
        || cadastro::get_ambiente(prestador)? != ambiente
    {
        return Err(Erro::valor(
            "O ambiente do prestador mudou. Reabra o lote e confira antes de emitir.",
        ));
    }
    Ok(())
}

fn validar(prestador: &str, lote: &Lote) -> Res<()> {
    if !identificador(&lote.id)
        || lote.nome.trim().is_empty()
        || lote.nome.chars().count() > 100
        || lote.linhas.len() > 1000
    {
        return Err(Erro::valor(
            "Informe um nome e inclua até 1000 linhas no lote.",
        ));
    }
    cadastro::get_prestador_form(prestador)?;
    let mut ids = std::collections::HashSet::new();
    let mut pares = std::collections::HashSet::new();
    for (i, linha) in lote.linhas.iter().enumerate() {
        if !identificador(&linha.id)
            || !identificador(&linha.servico)
            || crate::texto::only_doc(&linha.tomador) != linha.tomador
            || !ids.insert(&linha.id)
            || !pares.insert((&linha.tomador, &linha.servico))
        {
            return Err(Erro::valor(format!(
                "Linha {}: identificador inválido ou cliente/serviço duplicados.",
                i + 1
            )));
        }
        if !cadastro::tomador_cadastrado(prestador, &linha.tomador)? {
            return Err(Erro::valor(format!(
                "Linha {}: cliente não cadastrado.",
                i + 1
            )));
        }
        cadastro::get_servico(prestador, &linha.tomador, &linha.servico)?;
        let data = NaiveDate::parse_from_str(&linha.competencia, "%Y-%m-%d")
            .map_err(|_| Erro::valor(format!("Linha {}: competência inválida.", i + 1)))?;
        if data.format("%Y-%m-%d").to_string() != linha.competencia
            || data > Local::now().date_naive()
        {
            return Err(Erro::valor("A competência não pode ser futura."));
        }
        let erros = linha.form.validate(false);
        if !erros.is_empty() {
            return Err(Erro::valor(format!(
                "Linha {}: {}",
                i + 1,
                erros.join("; ")
            )));
        }
    }
    Ok(())
}
fn salvar(prestador: &str, mut lote: Lote) -> Res<Value> {
    lote.nome = lote.nome.trim().to_owned();
    validar(prestador, &lote)?;
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if eh_execucao(&tx, prestador, &lote.id)? {
        return Err(Erro::valor(
            "O histórico de uma emissão não pode ser editado.",
        ));
    }
    let atual: Option<(i64, String)> = tx
        .query_row(
            "SELECT revisao, documento ->> '$.nome' FROM lote WHERE prestador=?1 AND id=?2",
            params![prestador, lote.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if atual.as_ref().map_or(0, |(revisao, _)| *revisao) != lote.revisao {
        return Err(Erro::valor(
            "Este lote mudou em outra janela. Reabra antes de salvar.",
        ));
    }
    if lote.nome.chars().count() > LIMITE_NOME
        && atual
            .as_ref()
            .is_none_or(|(_, anterior)| anterior.trim() != lote.nome)
    {
        return Err(Erro::valor("O nome do lote pode ter até 30 caracteres."));
    }
    let nome = lote.nome.to_lowercase();
    // Modelos antigos com nomes repetidos continuam editáveis até serem renomeados.
    if atual
        .as_ref()
        .is_none_or(|(_, anterior)| anterior.trim().to_lowercase() != nome)
    {
        let mut st = tx.prepare(
            "SELECT l.documento ->> '$.nome' FROM lote l
             WHERE l.prestador=?1 AND l.id<>?2 AND NOT EXISTS (
                SELECT 1 FROM lote_execucao e WHERE e.prestador=l.prestador AND e.id=l.id
             )",
        )?;
        let nomes = st.query_map(params![prestador, lote.id], |r| r.get::<_, String>(0))?;
        for existente in nomes {
            if existente?.trim().to_lowercase() == nome {
                return Err(Erro::valor("Já existe um lote com este nome."));
            }
        }
    }
    // Alterações em linha que já tem tentativa não apagam seu histórico.
    lote.revisao += 1;
    tx.execute("INSERT INTO lote(prestador,id,documento,revisao) VALUES(?1,?2,?3,?4) ON CONFLICT(prestador,id) DO UPDATE SET documento=excluded.documento,revisao=excluded.revisao",params![prestador,lote.id,serde_json::to_string(&lote)?,lote.revisao])?;
    tx.commit()?;
    Ok(serde_json::to_value(lote)?)
}

fn eh_execucao(con: &rusqlite::Connection, prestador: &str, id: &str) -> Res<bool> {
    Ok(con.query_row(
        "SELECT EXISTS(SELECT 1 FROM lote_execucao WHERE prestador=?1 AND id=?2)",
        params![prestador, id],
        |r| r.get(0),
    )?)
}

fn excluir(prestador: &str, id: &str, revisao: i64) -> Res<Value> {
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if eh_execucao(&tx, prestador, id)? {
        return Err(Erro::valor(
            "O histórico de uma emissão não pode ser excluído.",
        ));
    }
    migrar_historico_na_transacao(&tx, prestador)?;
    let removidos = tx.execute(
        "DELETE FROM lote WHERE prestador=?1 AND id=?2 AND revisao=?3",
        params![prestador, id, revisao],
    )?;
    if removidos == 0 {
        return Err(Erro::valor(
            "Este lote mudou ou já foi excluído. Atualize a lista.",
        ));
    }
    tx.commit()?;
    Ok(Value::Null)
}
fn extras(linha: &Linha) -> crate::config_dps::Forcados {
    vec![(("dps".into(), "dCompet".into()), linha.competencia.clone())]
}
fn conferir_linha(prestador: &str, linha: &Linha, ambiente: &str) -> Res<()> {
    emissao::validar_leiaute_transmissao(&linha.form.cTribNac, ambiente)?;
    emissao::preview_emissao_com(
        prestador,
        &linha.tomador,
        ambiente,
        &linha.servico,
        Some(&linha.form),
        &extras(linha),
        true,
    )?;
    Ok(())
}

/// Avisos tributários (tabela escolhida e Anexo VIII) de cada linha, para a tela mostrar antes
/// de transmitir. Não bloqueia.
fn avisos_tributacao(prestador: &str, lote: &Lote) -> Res<Value> {
    validar(prestador, lote)?;
    let ambiente = crate::cadastro::get_ambiente(prestador)?;
    let mut out = Vec::new();
    for linha in &lote.linhas {
        let avisos = emissao::avisos_tributacao(&linha.form, false, &ambiente, &linha.competencia);
        if !avisos.is_empty() {
            out.push(json!({"linha": linha.id, "servico": linha.servico, "tomador": linha.tomador, "avisos": avisos}));
        }
    }
    Ok(json!(out))
}

fn conferir(prestador: &str, lote: &Lote, ambiente: &str) -> Res<Value> {
    validar(prestador, lote)?;
    ambiente_valido(prestador, ambiente)?;
    let mut erros = Vec::new();
    for linha in &lote.linhas {
        if let Err(e) = conferir_linha(prestador, linha, ambiente) {
            erros.push(json!({"linha":linha.id,"erro":e.msg}));
        }
    }
    Ok(
        json!({"valido":erros.is_empty(),"erros":erros,"revisao":lote.revisao,"quantidade":lote.linhas.len()}),
    )
}
fn conferir_ambiente_execucao(prestador: &str, id: &str, ambiente: &str) -> Res<()> {
    let salvo: Option<String> = banco::conn()?
        .query_row(
            "SELECT ambiente FROM lote_execucao WHERE prestador=?1 AND id=?2",
            params![prestador, id],
            |r| r.get(0),
        )
        .optional()?;
    match salvo.as_deref() {
        Some(a) if a == ambiente => Ok(()),
        Some(_) => Err(Erro::valor(
            "O ambiente desta emissão é diferente do ambiente selecionado.",
        )),
        None => Err(Erro::valor(
            "Inicie uma emissão do lote antes de transmitir suas linhas.",
        )),
    }
}

fn conferir_aberta(prestador: &str, id: &str) -> Res<()> {
    let encerrada: bool = banco::conn()?.query_row(
        "SELECT EXISTS(SELECT 1 FROM lote_execucao_fim WHERE prestador=?1 AND id=?2)",
        params![prestador, id],
        |r| r.get(0),
    )?;
    if encerrada {
        return Err(Erro::valor("Esta execução já foi concluída."));
    }
    Ok(())
}

struct Envio<'a> {
    prestador: &'a str,
    id: &'a str,
    ambiente: &'a str,
    linha: &'a Linha,
}

impl Envio<'_> {
    fn atual(&self) -> Res<(String, Value)> {
        let atual = banco::conn()?
            .query_row(
                "SELECT estado,resultado FROM lote_envio
             WHERE prestador=?1 AND lote=?2 AND linha=?3 AND ambiente=?4 AND competencia=?5",
                params![
                    self.prestador,
                    self.id,
                    self.linha.id,
                    self.ambiente,
                    self.linha.competencia
                ],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        Ok(atual.map_or_else(
            || (String::new(), Value::Null),
            |(estado, documento)| {
                (
                    estado,
                    serde_json::from_str(&documento).unwrap_or(Value::Null),
                )
            },
        ))
    }

    fn guardar(&self, con: &rusqlite::Connection, estado: &str, resultado: &Value) -> Res<()> {
        con.execute(
            "INSERT INTO lote_envio VALUES(?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(prestador,lote,linha,ambiente,competencia)
             DO UPDATE SET estado=excluded.estado,resultado=excluded.resultado",
            params![
                self.prestador,
                self.id,
                self.linha.id,
                self.ambiente,
                self.linha.competencia,
                estado,
                resultado.to_string()
            ],
        )?;
        Ok(())
    }

    fn arquivar_tentativa(&self, con: &rusqlite::Connection) -> Res<()> {
        con.execute(
            "INSERT INTO lote_tentativa(prestador,lote,linha,ambiente,competencia,estado,resultado)
             SELECT prestador,lote,linha,ambiente,competencia,estado,resultado FROM lote_envio
             WHERE prestador=?1 AND lote=?2 AND linha=?3 AND ambiente=?4 AND competencia=?5",
            params![
                self.prestador,
                self.id,
                self.linha.id,
                self.ambiente,
                self.linha.competencia
            ],
        )?;
        Ok(())
    }

    fn pendente(&self, resultado: &Value) -> Res<emissao::PendenteInfo> {
        let id = resultado["fila"]["id"].as_str().ok_or_else(|| {
            Erro::valor(
                "Esta tentativa não tem a DPS assinada. Confira o envio no portal da NFS-e.",
            )
        })?;
        let meta: Option<String> = banco::conn()?.query_row(
            "SELECT meta FROM pendente WHERE prestador=?1 AND id=?2 AND situacao='lote'",
            params![self.prestador, id],
            |r| r.get(0),
        ).optional()?;
        let p = meta
            .map(|meta| serde_json::from_str::<emissao::PendenteInfo>(&meta))
            .transpose()?
            .filter(|p| p.id == id && p.tp_amb == self.ambiente && p.tomador == self.linha.tomador)
            .ok_or_else(|| Erro::valor(
                "Não foi possível localizar a DPS assinada desta linha. Confira a nota antes de concluir.",
            ))?;
        Ok(p)
    }

    // Somente consulta a SEFIN. Um retorno inconclusivo conserva a DPS na fila do lote.
    fn conferir_remocao(&self, estado: &str, resultado: &Value) -> Res<(bool, Option<emissao::PendenteInfo>)> {
        if !matches!(estado, "fila" | "conferir" | "enviando") {
            return Ok((true, None));
        }
        let p = self.pendente(resultado)?;
        // Nenhuma tentativa desta DPS chegou à SEFIN: não há o que conferir lá.
        if p.nunca_chegou && p.chave.trim().is_empty() {
            return Ok((true, Some(p)));
        }
        match emissao::entregar_pendente_do_lote(self.prestador, &p, true) {
            Ok(_) => Ok((false, None)),
            Err(e) if e.tipo == "DpsNaoLocalizada" => Ok((true, Some(p))),
            Err(mut e) => {
                e.msg = format!("DPS nº {}. Não foi possível confirmar a situação na SEFIN. {}", p.n_dps, e.msg);
                Err(e)
            }
        }
    }

    fn arquivar_dps(&self, con: &rusqlite::Connection, id: &str) -> Res<()> {
        con.execute(
            "UPDATE pendente SET situacao='lote_arquivada_' || lower(hex(randomblob(8)))
             WHERE prestador=?1 AND id=?2 AND situacao='lote'",
            params![self.prestador, id],
        )?;
        Ok(())
    }

    fn preparar(&self) -> Res<emissao::PendenteInfo> {
        let linha = self.linha;
        if !cadastro::tomador_cadastrado(self.prestador, &linha.tomador)? {
            return Err(Erro::valor(
                "O cliente desta linha não está mais cadastrado.",
            ));
        }
        let cert = cadastro::cert_da_emissao(self.prestador, &linha.form)?;
        let forcados = extras(linha);
        let resultado = emissao::emitir_com_preparo(
            self.prestador,
            &linha.tomador,
            &linha.servico,
            &cert,
            self.ambiente,
            &forcados,
            Some(&linha.form),
            Some(&|dps| {
                let (mut p, xml) = emissao::preparar_pendente(
                    self.prestador,
                    &linha.tomador,
                    &linha.servico,
                    &linha.tomador,
                    &linha.form.vServ,
                    &dps,
                    &Value::Null,
                )?;
                p.reservada = true;
                // Reservada e ainda não enviada: o envio marca o contrário antes do POST.
                p.nunca_chegou = true;
                let meta = serde_json::to_value(&p)?;
                let contador = cadastro::ensure_last_dps(self.prestador, self.ambiente)?;
                let mut con = banco::conn()?;
                let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
                // O XML e o número são reservados juntos antes de qualquer POST.
                emissao::reservar_dps_em(&tx, self.prestador, &p, "lote", &xml, &dps.shadow_config, &contador)?;
                self.guardar(&tx, "fila", &json!({"fila":meta}))?;
                tx.commit()?;
                Ok(meta)
            }),
            None,
        )?;
        Ok(serde_json::from_value(resultado)?)
    }

    fn transmitir(&self, estado: &str, documento: &Value) -> Res<Value> {
        let p = match estado {
            "emitida" | "removida" => {
                return Err(Erro::valor("Esta linha já foi tratada nesta execução."));
            }
            "fila" => self.pendente(documento)?,
            "conferir" | "enviando" => {
                return Err(Erro::valor(
                    "O envio anterior ficou sem confirmação e a DPS assinada não está disponível. Confira a nota no portal da NFS-e.",
                ));
            }
            _ => {
                let mut con = banco::conn()?;
                let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
                if estado == "falhou" {
                    self.arquivar_tentativa(&tx)?;
                }
                self.guardar(&tx, "preparando", documento)?;
                tx.commit()?;
                match self.preparar() {
                    Ok(p) => p,
                    Err(e) => {
                        self.guardar(
                            &con,
                            "falhou",
                            &json!({"erro":e.msg,"tipo":e.tipo,"fila":documento["fila"]}),
                        )?;
                        return Err(e);
                    }
                }
            }
        };
        let resultado = emissao::entregar_pendente_do_lote(self.prestador, &p, false);
        if let Err(e) = &resultado {
            // A SEFIN recusou sem processar e nenhuma tentativa anterior chegou: o número volta.
            let nao_processada = e.dado("dps_nao_processada") == &Value::Bool(true) && p.chave.is_empty();
            let rejeitada = e.tipo == "EmissionRejected"
                && !emissao::codigos_erro(e.dado("body")).is_empty()
                && p.chave.is_empty();
            let mut con = banco::conn()?;
            let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
            if nao_processada {
                emissao::liberar_numero_de_lote(&tx, self.prestador, &p)?;
                self.guardar(&tx, "falhou", &json!({"erro":e.msg,"tipo":e.tipo,"fila":p}))?;
            } else if rejeitada {
                self.arquivar_dps(&tx, &p.id)?;
                self.guardar(&tx, "falhou", &json!({"erro":e.msg,"tipo":e.tipo,"fila":p}))?;
            } else {
                self.guardar(&tx, "fila", &json!({"erro":e.msg,"fila":p}))?;
            }
            tx.commit()?;
        }
        resultado
    }
}

/// Emite uma linha do lote. Cada nota deixa no log o início e o resultado; a falha sai com o
/// motivo, inclusive quando a linha nem chega à SEFIN (permissão, ambiente, registro mudado).
fn emitir_linha(
    prestador: &str,
    id: &str,
    linha_id: &str,
    revisao: i64,
    ambiente: &str,
) -> Res<Value> {
    let saida = transmitir_linha(prestador, id, linha_id, revisao, ambiente);
    if let Err(e) = &saida {
        crate::registro::erro(
            "lotes",
            &format!(
                "Lote (registro {id}), linha {linha_id}, ambiente {ambiente}: a nota não foi emitida ({}): {}",
                e.tipo, e.msg
            ),
        );
    }
    saida
}

fn transmitir_linha(
    prestador: &str,
    id: &str,
    linha_id: &str,
    revisao: i64,
    ambiente: &str,
) -> Res<Value> {
    crate::permissoes::exigir("lotes.emitir")?;
    crate::permissoes::exigir("emitir.transmitir")?;
    let _trava = ENVIOS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    ambiente_valido(prestador, ambiente)?;
    conferir_ambiente_execucao(prestador, id, ambiente)?;
    conferir_aberta(prestador, id)?;
    let lote = obter(prestador, id)?;
    if lote.revisao != revisao {
        return Err(Erro::valor("O registro mudou. Abra-o novamente."));
    }
    let linha = encontrar_linha(&lote, linha_id)?;
    let envio = Envio {
        prestador,
        id,
        ambiente,
        linha,
    };
    let (estado, resultado) = envio.atual()?;
    // Início, resultado e motivo da falha de cada nota vão para o log (CNPJ/CPF saem mascarados).
    let rotulo = format!(
        "Lote \"{}\" (registro {id}), linha {linha_id}: tomador={} serviço={} competência={} ambiente={ambiente}",
        lote.nome, linha.tomador, linha.servico, linha.competencia
    );
    crate::registro::info("lotes", &format!("{rotulo}: emissão iniciada (prestador={prestador})."));
    let saida = envio.transmitir(&estado, &resultado)?;
    crate::registro::info(
        "lotes",
        &format!(
            "{rotulo}: NFS-e nº {} emitida, chave {}.",
            saida["official_nfse"]["nNFSe"].as_str().unwrap_or("?"),
            saida["chave"].as_str().filter(|c| !c.is_empty()).unwrap_or("?"),
        ),
    );
    Ok(saida)
}

fn encontrar_linha<'a>(lote: &'a Lote, id: &str) -> Res<&'a Linha> {
    lote.linhas
        .iter()
        .find(|l| l.id == id)
        .ok_or_else(|| Erro::valor("Linha não encontrada nesta execução."))
}

fn historico(prestador: &str, id: &str) -> Res<Vec<Value>> {
    let con = banco::conn()?;
    let mut historico = historico_em(&con, prestador, id)?;
    // A situação de cada nota emitida vem do Cofre (cancelada, substituída, data de emissão),
    // numa leitura só. O Cofre é complementar: sem ele, o registro continua aparecendo.
    let chaves: Vec<String> = historico
        .iter()
        .filter(|linha| linha["estado"] == "emitida")
        .filter_map(|linha| chave_nfse_resultado(&linha["resultado"]).map(str::to_owned))
        .collect();
    let referencias: Vec<&str> = chaves.iter().map(String::as_str).collect();
    let notas = crate::cofre::notas_por_chaves(prestador, &referencias).unwrap_or_default();
    for linha in &mut historico {
        if linha["estado"] != "emitida" {
            continue;
        }
        let resultado = &linha["resultado"];
        let numero = numero_nfse_resultado(resultado).map(str::to_owned);
        let chave = chave_nfse_resultado(resultado).map(str::to_owned);
        let mut emissao_em = resultado["official_nfse"]["dhProc"].as_str().map(str::to_owned);
        if let Some(chave) = &chave {
            linha["chave"] = json!(chave);
            if let Some(nota) = notas.get(chave).filter(|nota| {
                nota.papel == crate::cofre::PAPEL_EMITIDA && linha["ambiente"] == nota.amb
            }) {
                // Registros antigos podem ter guardado só a chave.
                if numero.is_none() && !nota.nNFSe.is_empty() {
                    linha["nNFSe"] = json!(nota.nNFSe);
                }
                linha["cancelada"] = json!(nota.cancelada);
                linha["substituida"] = json!(!nota.subst_por.trim().is_empty());
                if !nota.dhProc.trim().is_empty() {
                    emissao_em = Some(nota.dhProc.clone());
                }
            }
        }
        if let Some(numero) = numero {
            linha["nNFSe"] = json!(numero);
        }
        // O prazo do cancelamento direto conta da emissão; sem a data, vale a competência.
        let data = emissao_em
            .as_deref()
            .and_then(crate::texto::parse_iso_date)
            .or_else(|| linha["competencia"].as_str().and_then(crate::texto::parse_iso_date));
        let (pode, limite) = emissao::cancelamento_status(data);
        linha["pode_cancelar"] = json!(pode);
        linha["limite_cancelamento"] = json!(limite.map(|d| d.format("%Y-%m-%d").to_string()));
    }
    Ok(historico)
}

pub(crate) fn chave_nfse_resultado(resultado: &Value) -> Option<&str> {
    [
        &resultado["chave"],
        &resultado["official_nfse"]["chaveAcesso"],
        &resultado["chaveAcesso"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find(|s| crate::texto::chave_nfse_completa(s))
}

pub(crate) fn numero_nfse_resultado(resultado: &Value) -> Option<&str> {
    [&resultado["official_nfse"]["nNFSe"], &resultado["nNFSe"]]
        .into_iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|n| !n.is_empty())
}

fn historico_em(con: &rusqlite::Connection, prestador: &str, id: &str) -> Res<Vec<Value>> {
    let mut st = con.prepare(
        "SELECT linha,competencia,ambiente,estado,resultado FROM lote_envio
         WHERE prestador=?1 AND lote=?2",
    )?;
    let rows = st
        .query_map(params![prestador, id], |r| {
            let resultado: String = r.get(4)?;
            Ok(json!({
                "linha": r.get::<_, String>(0)?,
                "competencia": r.get::<_, String>(1)?,
                "ambiente": r.get::<_, String>(2)?,
                "estado": r.get::<_, String>(3)?,
                "resultado": serde_json::from_str::<Value>(&resultado).unwrap_or(Value::Null),
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub(crate) struct RegistroExportavel {
    pub lote: Lote,
    pub criado: String,
    pub ambiente: String,
    pub concluida: bool,
    pub historico: Vec<Value>,
}

pub(crate) fn registros_exportaveis(
    prestador: &str,
    ids: &[String],
) -> Res<Vec<RegistroExportavel>> {
    let mut con = banco::conn()?;
    // A lista e a situação das linhas usam a mesma visão do banco durante a leitura.
    let tx = con.transaction()?;
    let mut st = tx.prepare(
        "SELECT l.documento,e.criado,e.ambiente,f.id IS NOT NULL
         FROM lote_execucao e JOIN lote l ON l.prestador=e.prestador AND l.id=e.id
         LEFT JOIN lote_execucao_fim f ON f.prestador=e.prestador AND f.id=e.id
         WHERE e.prestador=?1 AND e.id=?2",
    )?;
    let mut registros = Vec::with_capacity(ids.len());
    let mut vistos = std::collections::HashSet::new();
    for id in ids {
        if !vistos.insert(id.as_str()) {
            continue;
        }
        let (doc, criado, ambiente, finalizada): (String, String, String, bool) = st
            .query_row(params![prestador, id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()?
            .ok_or_else(|| {
                Erro::valor(
                    "Um dos registros selecionados não está disponível para este prestador.",
                )
            })?;
        let lote: Lote = serde_json::from_str(&doc)?;
        let historico = historico_em(&tx, prestador, id)?;
        let encerradas: std::collections::HashSet<_> = historico
            .iter()
            .filter(|h| {
                h["ambiente"] == ambiente
                    && matches!(h["estado"].as_str(), Some("emitida" | "removida"))
            })
            .filter_map(|h| Some((h["linha"].as_str()?, h["competencia"].as_str()?)))
            .collect();
        let concluida = finalizada
            || lote
                .linhas
                .iter()
                .all(|l| encerradas.contains(&(l.id.as_str(), l.competencia.as_str())));
        registros.push(RegistroExportavel {
            lote,
            criado,
            ambiente,
            concluida,
            historico,
        });
    }
    Ok(registros)
}

const META_AVISO_LOTE: &str = "lotes.aviso_reenvio";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AvisoReenvio {
    ativo: bool,
    periodo: String,
    quantidade: u32,
    unidade: String,
}

impl AvisoReenvio {
    fn ler(con: &rusqlite::Connection) -> Res<Self> {
        let bruto = banco::get_meta_em(con, META_AVISO_LOTE)?;
        if bruto.is_empty() {
            return Ok(Self {
                ativo: true,
                periodo: "dia".into(),
                quantidade: 1,
                unidade: "dia".into(),
            });
        }
        Ok(serde_json::from_str(&bruto)?)
    }

    fn inicio(&self, agora: chrono::DateTime<Local>) -> Option<chrono::DateTime<Local>> {
        if !self.ativo {
            return None;
        }
        let (n, unidade) = if self.periodo == "custom" {
            (self.quantidade, self.unidade.as_str())
        } else {
            (1, self.periodo.as_str())
        };
        match unidade {
            "hora" => agora.checked_sub_signed(chrono::TimeDelta::hours(n.into())),
            "dia" => agora.checked_sub_signed(chrono::TimeDelta::days(n.into())),
            "semana" => agora.checked_sub_signed(chrono::TimeDelta::weeks(n.into())),
            "mes" => agora.checked_sub_months(chrono::Months::new(n)),
            _ => None,
        }
    }
}

fn iniciado_no_intervalo(
    con: &rusqlite::Connection,
    prestador: &str,
    origem: &str,
    agora: chrono::DateTime<Local>,
) -> Res<bool> {
    let Some(inicio) = AvisoReenvio::ler(con)?.inicio(agora) else {
        return Ok(false);
    };
    let mut st = con.prepare(
        "SELECT criado FROM lote_execucao WHERE prestador=?1 AND origem=?2 AND criado<>''",
    )?;
    let datas = st.query_map(params![prestador, origem], |r| r.get::<_, String>(0))?;
    for data in datas {
        let data = data?;
        let local = chrono::DateTime::parse_from_rfc3339(&data)
            .map(|d| d.with_timezone(&Local))
            .ok()
            .or_else(|| {
                let data = chrono::NaiveDateTime::parse_from_str(
                    &data.replace('T', " "),
                    "%Y-%m-%d %H:%M:%S%.f",
                )
                .ok()?;
                data.and_local_timezone(Local).earliest()
            });
        if local.is_some_and(|d| d >= inicio && d <= agora) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn iniciar_execucao(
    prestador: &str,
    id: &str,
    ambiente: &str,
    revisao: i64,
    confirmacao: &str,
) -> Res<Value> {
    crate::permissoes::exigir("lotes.emitir")?;
    crate::permissoes::exigir("emitir.transmitir")?;
    if banco::conn()?.query_row(
        "SELECT EXISTS(SELECT 1 FROM lote_execucao WHERE prestador=?1 AND id=?2)",
        params![prestador, id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Erro::valor(
            "Selecione o lote salvo para iniciar uma nova emissão.",
        ));
    }
    let mut lote = obter(prestador, id)?;
    if lote.revisao != revisao {
        return Err(Erro::valor("O lote mudou. Valide novamente."));
    }
    ambiente_valido(prestador, ambiente)?;
    if lote.linhas.is_empty() {
        return Err(Erro::valor("Inclua ao menos uma linha para emitir o lote."));
    }
    let origem = lote.id.clone();
    lote.id = format!(
        "exec-{}-{}",
        Local::now().timestamp_micros(),
        std::process::id()
    );
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let atual: i64 = tx.query_row(
        "SELECT revisao FROM lote WHERE prestador=?1 AND id=?2",
        params![prestador, origem],
        |r| r.get(0),
    )?;
    if atual != revisao {
        return Err(Erro::valor("O lote mudou. Valide novamente."));
    }
    let agora = Local::now();
    if confirmacao != "transmitir" && iniciado_no_intervalo(&tx, prestador, &origem, agora)? {
        return Err(Erro::novo(
            "LoteRepetidoNoIntervalo",
            "Este lote já teve uma transmissão iniciada no intervalo configurado.",
        ));
    }
    let tomadores: std::collections::BTreeSet<_> = lote.linhas.iter()
        .map(|linha| crate::texto::only_doc(&linha.tomador)).collect();
    let mut ocupados = Vec::new();
    for tomador in &tomadores {
        let cadastro = cadastro::config_tomador_file(prestador, tomador);
        if banco::revisao_tomador(&tx, &cadastro)?.is_none() {
            return Err(Erro::valor(format!("O tomador {} não está mais cadastrado.", crate::texto::format_documento(tomador))));
        }
        if emissao::tomador_em_emissao(&tx, prestador, tomador)? {
            ocupados.push(crate::texto::format_documento(tomador));
        }
    }
    if !ocupados.is_empty() {
        return Err(Erro::novo("TomadorEmEmissao", format!(
            "O lote não começou. Tomadores com emissão em andamento: {}.", ocupados.join(", "),
        )));
    }
    for tomador in tomadores {
        tx.execute("INSERT INTO lote_reserva VALUES(?1,?2,?3)", params![prestador, tomador, lote.id])?;
    }
    tx.execute(
        "INSERT INTO lote VALUES(?1,?2,?3,?4)",
        params![
            prestador,
            lote.id,
            serde_json::to_string(&lote)?,
            lote.revisao
        ],
    )?;
    tx.execute(
        "INSERT INTO lote_execucao VALUES(?1,?2,?3,?4,?5)",
        params![prestador, lote.id, origem, agora.to_rfc3339(), ambiente],
    )?;
    tx.commit()?;
    Ok(serde_json::to_value(lote)?)
}

// A versão inicial registrava tentativas diretamente no modelo reutilizável.
// Preserva esses registros em uma execução separada antes de listar o histórico.
fn migrar_historico_anterior(prestador: &str) -> Res<()> {
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
    migrar_historico_na_transacao(&tx, prestador)?;
    tx.commit()?;
    Ok(())
}

fn migrar_historico_na_transacao(tx: &rusqlite::Transaction<'_>, prestador: &str) -> Res<()> {
    let anteriores = {
        let mut st=tx.prepare("SELECT DISTINCT e.lote,e.ambiente,l.documento FROM lote_envio e JOIN lote l ON l.prestador=e.prestador AND l.id=e.lote WHERE e.prestador=?1 AND NOT EXISTS(SELECT 1 FROM lote_execucao x WHERE x.prestador=e.prestador AND x.id=e.lote)")?;
        st.query_map([prestador], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?
    };
    for (origem, ambiente, doc) in anteriores {
        let modelo: Lote = serde_json::from_str(&doc)?;
        let registros = {
            let mut st=tx.prepare("SELECT linha,competencia FROM lote_envio WHERE prestador=?1 AND lote=?2 AND ambiente=?3 ORDER BY linha,competencia")?;
            st.query_map(params![prestador, origem, ambiente], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        let novo_id = format!("anterior-{}-{}", Local::now().timestamp_micros(), ambiente);
        let mut snapshot = Lote {
            id: novo_id.clone(),
            nome: format!("{} (histórico anterior)", modelo.nome),
            revisao: modelo.revisao,
            linhas: Vec::new(),
        };
        for (i, (linha, competencia)) in registros.iter().enumerate() {
            // Sem os dados da linha antiga, conserva o registro no modelo de origem.
            let Some(base) = modelo.linhas.iter().find(|l| l.id == *linha) else {
                continue;
            };
            let mut copia = base.clone();
            copia.id = format!("anterior-{i}");
            copia.competencia = competencia.clone();
            tx.execute("UPDATE lote_envio SET lote=?6,linha=?7 WHERE prestador=?1 AND lote=?2 AND linha=?3 AND ambiente=?4 AND competencia=?5",params![prestador,origem,linha,ambiente,competencia,novo_id,copia.id])?;
            tx.execute("UPDATE lote_envio_servico SET lote=?6,linha=?7 WHERE prestador=?1 AND lote=?2 AND linha=?3 AND ambiente=?4 AND competencia=?5",params![prestador,origem,linha,ambiente,competencia,novo_id,copia.id])?;
            snapshot.linhas.push(copia);
        }
        if snapshot.linhas.is_empty() {
            continue;
        }
        tx.execute(
            "INSERT INTO lote VALUES(?1,?2,?3,?4)",
            params![
                prestador,
                novo_id,
                serde_json::to_string(&snapshot)?,
                snapshot.revisao
            ],
        )?;
        tx.execute(
            "INSERT INTO lote_execucao VALUES(?1,?2,?3,'',?4)",
            params![prestador, novo_id, origem, ambiente],
        )?;
    }
    Ok(())
}

fn execucoes(prestador: &str) -> Res<Value> {
    migrar_historico_anterior(prestador)?;
    let con = banco::conn()?;
    let mut st = con.prepare(
        "SELECT e.id,e.criado,e.ambiente,l.documento,f.id IS NOT NULL,
                (SELECT count(*) FROM lote_envio n
                 JOIN json_each(l.documento, '$.linhas') linha
                   ON linha.value ->> 'id'=n.linha AND linha.value ->> 'competencia'=n.competencia
                 WHERE n.prestador=e.prestador AND n.lote=e.id AND n.ambiente=e.ambiente
                   AND n.estado IN ('emitida','removida')),
                f.id IS NOT NULL AND EXISTS (
                    SELECT 1 FROM lote_envio n
                    WHERE n.prestador=e.prestador AND n.lote=e.id AND n.ambiente=e.ambiente
                      AND n.estado IN ('fila','enviando','conferir'))
         FROM lote_execucao e JOIN lote l ON l.prestador=e.prestador AND l.id=e.id
         LEFT JOIN lote_execucao_fim f ON f.prestador=e.prestador AND f.id=e.id
         WHERE e.prestador=?1 ORDER BY e.criado DESC",
    )?;
    let dados = st.query_map([prestador], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, bool>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, bool>(6)?,
        ))
    })?;
    let mut saida = Vec::new();
    for dado in dados {
        let (id, criado, ambiente, doc, finalizada, tratados, pendencias_encerradas) = dado?;
        let lote: Lote = serde_json::from_str(&doc)?;
        let restantes = lote
            .linhas
            .len()
            .saturating_sub(usize::try_from(tratados).unwrap_or_default());
        saida.push(json!({
            "id":id,"nome":lote.nome,"criado":criado,"ambiente":ambiente,
            "pendentes":if finalizada {0} else {restantes},
            "concluida": finalizada || restantes == 0,
            "pendencias_encerradas":pendencias_encerradas,
        }));
    }
    Ok(json!(saida))
}

// A execução já aparece como concluída quando todas as linhas foram emitidas ou removidas.
// A reserva deve terminar no mesmo commit que conclui a última linha.
pub(crate) fn liberar_execucoes_concluidas(con: &rusqlite::Connection, prestador: &str) -> Res<()> {
    con.execute(
        "DELETE FROM lote_reserva WHERE prestador=?1 AND lote IN (
            SELECT l.id FROM lote l JOIN lote_execucao e ON e.prestador=l.prestador AND e.id=l.id
            WHERE l.prestador=?1 AND l.id IN (SELECT lote FROM lote_reserva WHERE prestador=?1)
            AND NOT EXISTS (
                SELECT 1 FROM json_each(l.documento, '$.linhas') linha WHERE NOT EXISTS (
                    SELECT 1 FROM lote_envio n
                    WHERE n.prestador=l.prestador AND n.lote=l.id AND n.ambiente=e.ambiente
                    AND n.linha=linha.value ->> 'id' AND n.competencia=linha.value ->> 'competencia'
                    AND n.estado IN ('emitida','removida')
                )
            )
        )",
        [prestador],
    )?;
    Ok(())
}

fn alterar_linha(prestador: &str, a: &Value, editar: bool) -> Res<Value> {
    crate::permissoes::exigir("lotes.emitir.tratar")?;
    if editar {
        crate::permissoes::exigir("lotes.editar")?;
    }
    let _trava = ENVIOS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let id = crate::despacho::texto(a, "id")?;
    let linha_id = crate::despacho::texto(a, "linha")?;
    let ambiente = crate::despacho::texto(a, "ambiente")?;
    conferir_ambiente_execucao(prestador, id, ambiente)?;
    conferir_aberta(prestador, id)?;
    let mut lote = obter(prestador, id)?;
    let linha = encontrar_linha(&lote, linha_id)?;
    let envio = Envio {
        prestador,
        id,
        ambiente,
        linha,
    };
    let (estado, resultado) = envio.atual()?;
    if !matches!(estado.as_str(), "falhou" | "fila" | "conferir" | "enviando") {
        return Err(Erro::valor(
            "Apenas linhas com erro ou em contingência podem ser tratadas.",
        ));
    }
    let novo_form = if editar {
        let form: cadastro::ServicoForm = serde_json::from_value(a["form"].clone())?;
        let erros = form.validate(false);
        if !erros.is_empty() {
            return Err(Erro::valor(erros.join("; ")));
        }
        if matches!(estado.as_str(), "conferir" | "enviando") {
            return Err(Erro::valor(
                "Confira no portal da NFS-e a tentativa sem confirmação antes de corrigir os dados.",
            ));
        }
        Some(form)
    } else {
        None
    };
    let (remover, pendente) = envio.conferir_remocao(&estado, &resultado)?;
    if !remover {
        if editar {
            return Err(Erro::valor(
                "A DPS já tinha gerado uma NFS-e e o registro foi atualizado.",
            ));
        }
        return Ok(Value::Null);
    }
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // A SEFIN confirmou que não tem a DPS (E2404): ao editar ou remover a linha, o número volta.
    if let Some(p) = pendente {
        emissao::liberar_numero_de_lote(&tx, prestador, &p)?;
    }
    let foi_editada = novo_form.is_some();
    if foi_editada {
        envio.arquivar_tentativa(&tx)?;
        envio.guardar(&tx, "falhou", &json!({"fila":resultado["fila"]}))?;
    } else {
        envio.guardar(&tx, "removida", &resultado)?;
        liberar_execucoes_concluidas(&tx, prestador)?;
    }
    if let Some(form) = novo_form {
        let linha = lote
            .linhas
            .iter_mut()
            .find(|l| l.id == linha_id)
            .ok_or_else(|| Erro::valor("Linha não encontrada nesta execução."))?;
        linha.form = form;
        linha.editada = true;
        lote.revisao += 1;
        tx.execute(
            "UPDATE lote SET documento=?3,revisao=?4 WHERE prestador=?1 AND id=?2",
            params![prestador, id, serde_json::to_string(&lote)?, lote.revisao],
        )?;
    }
    tx.commit()?;
    if foi_editada {
        Ok(serde_json::to_value(lote)?)
    } else {
        Ok(Value::Null)
    }
}

fn finalizar(prestador: &str, a: &Value) -> Res<Value> {
    crate::permissoes::exigir("lotes.emitir.tratar")?;
    let _trava = ENVIOS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let id = crate::despacho::texto(a, "id")?;
    let ambiente = crate::despacho::texto(a, "ambiente")?;
    conferir_ambiente_execucao(prestador, id, ambiente)?;
    let lote = obter(prestador, id)?;
    let mut removidas = Vec::new();
    // A mesma trava da transmissão cobre a conferência e o commit. Ao conferir,
    // uma NFS-e encontrada pode ser recuperada e registrada mesmo se outra DPS falhar.
    for linha in &lote.linhas {
        let envio = Envio { prestador, id, ambiente, linha };
        let (estado, resultado) = envio.atual()?;
        if matches!(estado.as_str(), "emitida" | "removida") {
            continue;
        }
        let (remover, pendente) = envio.conferir_remocao(&estado, &resultado)?;
        if remover {
            removidas.push((envio, resultado, pendente));
        }
    }
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for (envio, resultado, pendente) in removidas {
        if let Some(p) = pendente {
            emissao::liberar_numero_de_lote(&tx, prestador, &p)?;
        }
        envio.guardar(&tx, "removida", &resultado)?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO lote_execucao_fim VALUES (?1,?2,?3)",
        params![prestador, id, Local::now().to_rfc3339()],
    )?;
    tx.execute("DELETE FROM lote_reserva WHERE prestador=?1 AND lote=?2", params![prestador, id])?;
    tx.commit()?;
    Ok(Value::Null)
}

pub fn executar(metodo: &str, a: &Value) -> Res<Value> {
    match metodo {
        "lotes.config_aviso" => return Ok(json!(AvisoReenvio::ler(&banco::conn()?)?)),
        "lotes.salvar_aviso" => {
            crate::permissoes::exigir("config.emissao")?;
            let aviso: AvisoReenvio = serde_json::from_value(a["config"].clone())?;
            if !matches!(aviso.periodo.as_str(), "dia" | "semana" | "mes" | "custom")
                || !(1..=99).contains(&aviso.quantidade)
                || !matches!(aviso.unidade.as_str(), "hora" | "dia" | "semana" | "mes")
            {
                return Err(Erro::valor(
                    "Informe um intervalo válido de 1 a 99 unidades.",
                ));
            }
            banco::set_meta(META_AVISO_LOTE, &serde_json::to_string(&aviso)?)?;
            return Ok(Value::Null);
        }
        _ => {}
    }
    let p = crate::despacho::texto(a, "prestador")?;
    match metodo {
        "lotes.execucoes" => execucoes(p),
        "lotes.repetido_intervalo" => Ok(json!(iniciado_no_intervalo(
            &banco::conn()?,
            p,
            crate::despacho::texto(a, "id")?,
            Local::now(),
        )?)),
        "lotes.iniciar" => iniciar_execucao(
            p,
            crate::despacho::texto(a, "id")?,
            crate::despacho::texto(a, "ambiente")?,
            a["revisao"]
                .as_i64()
                .ok_or_else(|| Erro::valor("Revisão ausente."))?,
            crate::despacho::texto_ou(a, "confirmacao_repeticao", ""),
        ),
        "lotes.remover_falha" => alterar_linha(p, a, false),
        "lotes.editar_linha" => alterar_linha(p, a, true),
        "lotes.finalizar" => finalizar(p, a),
        "lotes.listar" => {
            let con = banco::conn()?;
            let mut st =
                con.prepare("SELECT documento FROM lote WHERE prestador=?1 AND id NOT IN (SELECT id FROM lote_execucao WHERE prestador=?1) ORDER BY id")?;
            let docs = st
                .query_map([p], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let lotes = docs
                .iter()
                .map(|s| serde_json::from_str::<Value>(s))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(json!(lotes))
        }
        "lotes.obter" => Ok(serde_json::to_value(obter(
            p,
            crate::despacho::texto(a, "id")?,
        )?)?),
        "lotes.salvar" => salvar(p, serde_json::from_value(a["lote"].clone())?),
        "lotes.excluir" => excluir(
            p,
            crate::despacho::texto(a, "id")?,
            a["revisao"]
                .as_i64()
                .ok_or_else(|| Erro::valor("Revisão ausente."))?,
        ),
        "lotes.avisos_tributacao" => {
            avisos_tributacao(p, &obter(p, crate::despacho::texto(a, "id")?)?)
        }
        "lotes.validar" => conferir(
            p,
            &obter(p, crate::despacho::texto(a, "id")?)?,
            crate::despacho::texto(a, "ambiente")?,
        ),
        "lotes.emitir_linha" | "lotes.retransmitir" => emitir_linha(
            p,
            crate::despacho::texto(a, "id")?,
            crate::despacho::texto(a, "linha")?,
            a["revisao"]
                .as_i64()
                .ok_or_else(|| Erro::valor("Revisão ausente."))?,
            crate::despacho::texto(a, "ambiente")?,
        ),
        "lotes.historico" => Ok(json!(historico(p, crate::despacho::texto(a, "id")?)?)),
        _ => Err(Erro::valor("Operação de lote desconhecida.")),
    }
}
