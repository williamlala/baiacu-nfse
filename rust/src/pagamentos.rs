//! Pagamentos: as contas de pagamento do prestador, os lançamentos e o que foi recebido.
//!
//! **Conta de pagamento** (`receber_grupo`): de um cliente, com um nome em maiúsculas que não se repete no
//! mesmo cliente. É de dois tipos:
//!
//! - **de serviço** (`servico_nome` preenchido): nasce sozinha com cada serviço do cadastro
//!   ([servico_salvo_em], [contas_dos_servicos]). Só entram nela as notas desse serviço, nunca um
//!   lançamento à mão. Excluído o serviço, `servico` fica em branco e a conta continua com o que tem;
//! - **de controle**: a que a pessoa cria (um acordo, uma multa). Recebe saldos devedores lançados à mão e
//!   não tem ligação com as notas.
//!
//! **Crédito de cliente**: o que ele pagou antecipado. Não é conta nem fica em nenhuma: é um valor só por
//! cliente, que a pessoa inclui e desconta ([incluir_credito_em], [descontar_credito_em]) e que serve de
//! forma de pagamento (`credito`) numa nota ou num saldo devedor. Por baixo, cada inclusão é um lançamento
//! de tipo `credito` guardado numa linha sem nome de `receber_grupo` ([guarda_do_credito]), e o que se usa
//! sai do mais antigo (`receber_pagamento.credito` diz de qual). O que resta é calculado, nunca guardado
//! ([creditos_do_cliente]).
//!
//! **Lançamento** (`receber_conta`, aqui `Mes`): uma parte de um registro da conta, com valor e vencimento
//! próprios; é dela que saem o saldo e o atraso. O registro é o que a tela mostra numa linha só, e
//! [salvar_registro_em] muda as partes dele juntas: o que já foi recebido e uma para cada agendamento.
//!
//! - O da NFS-e é achado pelo número dela, e a soma das partes é o valor da nota.
//! - O lançado à mão tem nome e é um saldo devedor (`tipo` `devedor`): o que o cliente deve. `registro` diz
//!   de qual lançamento a parte é, e o valor dele é o que tiver de recebido e de agendado.
//!
//! **Histórico** (`receber_historico`): cada mudança grava, na mesma transação, quem fez, quando, sobre o
//! quê e com que valores ([anotar]). Só cresce: o que foi excluído continua contado nele.
//!
//! **Ambiente**: conta e lançamento valem em produção e em homologação, tanto faz onde foram criados.
//! Só a nota vinculada separa: o lançamento dela conta no ambiente em que foi emitida (`ambiente`: '1'
//! produção, '2' homologação, em branco os dois). O crédito usado numa nota de homologação continua
//! inteiro em produção.
//!
//! **Vínculo com a nota**: o pagamento só fica vinculado quando a nota é emitida ou entra em
//! contingência. O pedido da tela é guardado antes do envio (`receber_vinculo`) e gravado depois dele
//! ([VinculoDaEmissao]); em contingência, a chave da nota é provisória ([NA_FILA]) até ela sair. O crédito
//! de cliente que a nota vai usar fica reservado desde o pedido ([reservas]): ninguém mais o gasta enquanto
//! a SEFIN não responde.
//!
//! **Quem autoriza é o núcleo**, em toda operação: no Baiacu Server, o servidor. A tela só pede. Conferir e
//! gravar são uma transação só ([em_transacao], que espera a vez de quem está gravando), e a tela diz o que
//! mostrava (`saldo`, `de`, `versao`, `lancamentos`): se outra pessoa mudou aquilo no meio, o pedido é
//! recusado, e não se recebe duas vezes a mesma parcela nem se gasta duas vezes o mesmo crédito.
//!
//! **Pendências**: a nota que perdeu o efeito (cancelada, envio cancelado ou recusado) leva os
//! lançamentos dela para PENDÊNCIAS (`receber_conta.pendencia`), que a tela mostra como a primeira
//! conta do cliente. Eles não contam nos totais nem se editam: só saem de lá quando a pessoa resolve
//! ([resolver_pendencia_em]). A nota substituída passa os lançamentos para a substituta. Quem confere
//! tudo isso é [acertar]: as notas estão em outro banco (o Cofre), e uma queda no meio se resolve na
//! próxima vez.
//!
//! Fica no `dados.db` (o backup já leva): o da instalação ou, no Modo Cliente e no navegador, o do Baiacu
//! Server (Windows e Linux).
//!
//! Valores em centavos (inteiros). O saldo nunca é guardado: é o valor do lançamento menos os
//! pagamentos que não foram estornados. O que foi recebido não se apaga: o pagamento é estornado
//! (com motivo) e o lançamento é cancelado (com motivo). Só o lançamento ou a conta sem nada recebido
//! (nunca pago, ou com tudo estornado: um teste, um engano) pode ser excluído.
//!
//! Os campos do pagamento (forma, valor, data e identificador da transação com até 35
//! caracteres) foram pensados para caber no grupo gPgtoVinc da NT 009, que ainda não está no
//! leiaute 1.02 em uso: hoje o vínculo é só interno, nada vai para a NFS-e.
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use chrono::{Months, NaiveDate};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::argumentos::{inteiro, logico, texto, texto_ou};
use crate::cofre::so_doc;
use crate::erro::{Erro, Res};
use crate::registro::{self, mascarar};
use crate::{banco, cofre};

/// Formas de pagamento aceitas (código, rótulo). A tela tem a mesma lista
/// (`lib/flutter/telas/vincular_pagamento.dart`, `formasPagamento`).
pub const FORMAS: [(&str, &str); 9] = [
    ("pix", "Pix"),
    ("dinheiro", "Dinheiro"),
    ("boleto", "Boleto"),
    ("cartao_credito", "Cartão de crédito"),
    ("cartao_debito", "Cartão de débito"),
    ("transferencia", "Transferência"),
    ("cheque", "Cheque"),
    ("outro", "Outro"),
    (CREDITO, "Crédito de cliente"),
];
/// A forma de pagamento que usa o crédito de cliente, e o tipo do lançamento que o guarda.
const CREDITO: &str = "credito";
/// O tipo do lançamento que o cliente ainda deve.
const DEVEDOR: &str = "devedor";
/// A forma do que se desconta do crédito de cliente sem devolver dinheiro a ele.
const AJUSTE: &str = "ajuste";
/// A do que se tirava do crédito até 23/12/2026, sem dizer como.
const BAIXA: &str = "baixa";
/// Pagamentos (ou agendamentos) de uma vez (o gPgtoVinc da NT 009 aceita até 99).
pub const MAX_PAGAMENTOS: usize = 99;
/// Identificador da transação (como o idTransacao do gPgtoVinc).
pub const MAX_ID_TRANSACAO: usize = 35;
/// Meses de uma repetição mensal.
pub const MAX_REPETICOES: i64 = 60;
/// 15 dígitos com 2 casas, como os valores da NFS-e (TSDec15V2).
const MAX_CENTAVOS: i64 = 9_999_999_999_999_99;
const MAX_NOME: usize = 150;
const MAX_DESCRICAO: usize = 200;
const MAX_OBSERVACAO: usize = 500;
const MAX_MOTIVO: usize = 255;
/// Lançamentos cancelados ou excluídos de uma vez.
const MAX_LOTE: usize = 1000;
/// Linhas do histórico numa consulta, das mais novas para as mais antigas.
const MAX_HISTORICO: usize = 1000;
/// Como o crédito do cliente se chama no histórico.
const CREDITO_DE_CLIENTE: &str = "Crédito de cliente";
/// Para quem tenta mexer num crédito como se fosse um lançamento de conta.
const SO_EM_GERENCIAR: &str = "O crédito de cliente se muda em Gerenciar crédito.";

const LOG: &str = "pagamentos";

/// Porta `pagamentos.*` (ver `despacho`). Toda chamada leva o prestador da sessão.
pub fn executar(metodo: &str, a: &Value) -> Res<Value> {
    let prestador = so_doc(texto(a, "prestador")?);
    if prestador.is_empty() {
        return Err(Erro::valor("Selecione um prestador."));
    }
    let ctx = Ctx::agora();
    let nulo = Value::Null;
    let r = match metodo {
        "pagamentos.listar" => {
            acertar(&prestador);
            contas_dos_servicos(&prestador);
            listar(&banco::conn()?, &ctx, &prestador)
        }
        "pagamentos.historico" => historico(&banco::conn()?, &prestador, a),
        "pagamentos.salvar_mes" => em_transacao(|con| {
            let repetir = a.get("repetir_meses").and_then(Value::as_i64).unwrap_or(0);
            salvar_mes_em(con, &ctx, &prestador, a.get("mes").unwrap_or(&nulo), repetir)
        }),
        "pagamentos.salvar_conta" => {
            em_transacao(|con| salvar_conta_em(con, &ctx, &prestador, a.get("conta").unwrap_or(&nulo)))
        }
        "pagamentos.cancelar_conta" => em_transacao(|con| {
            cancelar_em(con, &ctx, &prestador, &Alvo::ler(a)?, texto_ou(a, "motivo", ""))
        }),
        "pagamentos.reabrir_conta" => {
            em_transacao(|con| reabrir_em(con, &ctx, &prestador, &Alvo::ler(a)?))
        }
        "pagamentos.excluir_conta" => em_transacao(|con| {
            let alvo = Alvo::ler(a)?;
            if let Alvo::Conta(id) = alvo {
                conferir_lancamentos(con, &ctx, &prestador, id, inteiro(a, "lancamentos")?)?;
            }
            excluir_em(con, &ctx, &prestador, &alvo)
        }),
        "pagamentos.resolver_pendencia" => em_transacao(|con| {
            resolver_pendencia_em(
                con, &ctx, &prestador, texto(a, "nota")?, texto(a, "destino")?, texto_ou(a, "motivo", ""),
            )
        }),
        // Gerenciar pagamentos também recebe e estorna: pede as duas permissões (a de lançar é a do catálogo).
        "pagamentos.salvar_registro" => crate::permissoes::exigir("pagamentos.receber").and_then(|()| {
            em_transacao(|con| salvar_registro_em(con, &ctx, &prestador, a.get("registro").unwrap_or(&nulo)))
        }),
        "pagamentos.renomear_lancamento" => em_transacao(|con| renomear_em(con, &ctx, &prestador, a)),
        "pagamentos.incluir_credito" => em_transacao(|con| incluir_credito_em(con, &ctx, &prestador, a)),
        "pagamentos.descontar_credito" => em_transacao(|con| descontar_credito_em(con, &ctx, &prestador, a)),
        "pagamentos.estornar_pagamento" => em_transacao(|con| {
            estornar_pagamento_em(con, &ctx, &prestador, inteiro(a, "id")?, texto_ou(a, "motivo", ""))
        }),
        "pagamentos.conta_da_nota" => PerguntaDaNota::ler(a).and_then(|p| {
            acertar(&prestador);
            conta_da_nota(&banco::conn()?, &prestador, &p)
        }),
        _ => return Err(Erro::valor(format!("método desconhecido: {metodo}"))),
    };
    if let Err(e) = &r {
        registro::aviso(
            LOG,
            &format!("{metodo} recusado: {} (prestador={})", e.msg, mascarar(&prestador)),
        );
    }
    r
}

// --------------------------------------------------------------------------------------------- //
// Contexto e utilidades
// --------------------------------------------------------------------------------------------- //

/// Data de hoje, instante e operador: fixados no início da operação (e nos testes).
pub(crate) struct Ctx {
    pub hoje: NaiveDate,
    pub agora: String,
    pub quem: String,
}

impl Ctx {
    fn agora() -> Self {
        let agora = chrono::Local::now();
        Ctx {
            hoje: agora.date_naive(),
            agora: agora.format("%Y-%m-%dT%H:%M:%S").to_string(),
            quem: crate::permissoes::operador_da_sessao()
                .map(|u| u.login)
                .unwrap_or_default(),
        }
    }

    /// O que o programa faz sozinho: no histórico, sem operador.
    fn automatico() -> Self {
        Ctx { quem: String::new(), ..Self::agora() }
    }
}

fn em_transacao<T>(f: impl FnOnce(&Connection) -> Res<T>) -> Res<T> {
    let mut con = banco::conn()?;
    let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let v = f(&tx)?;
    tx.commit()?;
    Ok(v)
}

/// 150000 -> "R$ 1.500,00".
pub fn reais(centavos: i64) -> String {
    let abs = centavos.unsigned_abs();
    let inteiro = (abs / 100).to_string();
    let mut grupos = String::new();
    for (i, c) in inteiro.chars().enumerate() {
        if i > 0 && (inteiro.len() - i) % 3 == 0 {
            grupos.push('.');
        }
        grupos.push(c);
    }
    format!("{}R$ {grupos},{:02}", if centavos < 0 { "-" } else { "" }, abs % 100)
}

/// Valor em reais (como vem do Cofre) -> centavos, arredondado.
fn centavos_de(reais: f64) -> i64 {
    if reais.is_finite() { (reais * 100.0).round() as i64 } else { 0 }
}

fn data(texto: &str, rotulo: &str) -> Res<NaiveDate> {
    NaiveDate::parse_from_str(texto.trim(), "%Y-%m-%d")
        .map_err(|_| Erro::valor(format!("{rotulo} inválida.")))
}

fn centavos(v: &Value, rotulo: &str) -> Res<i64> {
    let n = v
        .as_i64()
        .ok_or_else(|| Erro::valor(format!("{rotulo}: informe o valor.")))?;
    if n <= 0 {
        return Err(Erro::valor(format!("{rotulo}: o valor precisa ser maior que zero.")));
    }
    if n > MAX_CENTAVOS {
        return Err(Erro::valor(format!("{rotulo}: valor acima do limite.")));
    }
    Ok(n)
}

/// Texto de um campo, aparado e sem caracteres de controle (quebra de linha só onde se pede).
fn campo(v: &Value, nome: &str, max: usize, rotulo: &str, linhas: bool) -> Res<String> {
    let t = v.get(nome).and_then(Value::as_str).unwrap_or("").trim();
    if t.chars().any(|c| c.is_control() && !(linhas && (c == '\n' || c == '\r'))) {
        return Err(Erro::valor(format!("{rotulo}: há caracteres inválidos.")));
    }
    if t.chars().count() > max {
        return Err(Erro::valor(format!("{rotulo}: no máximo {max} caracteres.")));
    }
    Ok(t.to_string())
}

fn motivo(texto: &str, rotulo: &str) -> Res<String> {
    let t = texto.trim();
    if t.chars().count() < 3 {
        return Err(Erro::valor(format!("Informe o motivo {rotulo}.")));
    }
    if t.chars().count() > MAX_MOTIVO || t.chars().any(char::is_control) {
        return Err(Erro::valor(format!("Motivo {rotulo}: no máximo {MAX_MOTIVO} caracteres, numa linha.")));
    }
    Ok(t.to_string())
}

/// "2026-12-17" ou "2026-12-17T10:00:00" -> "17/12/2026".
fn dia_br(iso: &str) -> String {
    match iso.get(..10).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
        Some(d) => d.format("%d/%m/%Y").to_string(),
        None => iso.to_string(),
    }
}

/// "NFS-e nº 118" ou, ainda sem ela, "DPS nº 101".
fn nome_da_nota(chave: &str, numero: &str) -> String {
    format!("{} nº {numero}", if chave.starts_with(NA_FILA) { "DPS" } else { "NFS-e" })
}

fn mais_meses(d: NaiveDate, meses: i64) -> Res<NaiveDate> {
    u32::try_from(meses)
        .ok()
        .and_then(|m| d.checked_add_months(Months::new(m)))
        .ok_or_else(|| Erro::valor("Data fora do intervalo permitido."))
}

// --------------------------------------------------------------------------------------------- //
// Histórico
// --------------------------------------------------------------------------------------------- //

/// Conta no histórico o que acabou de ser feito numa conta. `alvo`: a nota ou o lançamento de que se
/// trata ("NFS-e nº 118"), em branco quando é a própria conta.
fn anotar(
    con: &Connection, ctx: &Ctx, prestador: &str, conta: i64, alvo: &str, acao: &str, detalhe: &str,
) -> Res<()> {
    con.prepare_cached(
        "INSERT INTO receber_historico (prestador, conta, conta_nome, tomador, tomador_nome, alvo, acao,
             detalhe, quando, quem)
         SELECT ?1, id, nome, tomador, tomador_nome, ?3, ?4, ?5, ?6, ?7
         FROM receber_grupo WHERE prestador = ?1 AND id = ?2",
    )?
    .execute(params![prestador, conta, alvo, acao, detalhe, ctx.agora, ctx.quem])?;
    Ok(())
}

/// O mesmo para vários lançamentos: uma linha por registro (as parcelas de uma nota são um só).
/// `detalhe` recebe a soma dos valores dele.
fn anotar_registros(
    con: &Connection, ctx: &Ctx, prestador: &str, meses: &[Mes], acao: &str,
    detalhe: impl Fn(i64) -> String,
) -> Res<()> {
    let mut registros: Vec<(&Mes, i64)> = Vec::new();
    for m in meses {
        match registros.iter_mut().find(|(r, _)| r.mesmo_registro(m)) {
            Some((_, valor)) => *valor += m.valor,
            None => registros.push((m, m.valor)),
        }
    }
    registros
        .iter()
        .try_for_each(|(m, valor)| anotar(con, ctx, prestador, m.conta, &m.registro(), acao, &detalhe(*valor)))
}

/// O que mudou entre (campo, antes, depois): "valor: de R$ 100,00 para R$ 200,00; vencimento: …". Em
/// branco, nada mudou.
fn diferencas(campos: &[(&str, String, String)]) -> String {
    let mudou = campos.iter().filter(|(_, antes, depois)| antes != depois).map(|(campo, antes, depois)| {
        match (antes.as_str(), depois.as_str()) {
            ("", _) => format!("{campo}: {depois}"),
            (_, "") => format!("{campo}: sem (era {antes})"),
            _ => format!("{campo}: de {antes} para {depois}"),
        }
    });
    mudou.collect::<Vec<_>>().join("; ")
}

/// O histórico das contas que não existem mais fica só no cliente: o número delas volta a ser usado.
fn soltar_historico(con: &Connection, prestador: &str) -> Res<()> {
    con.execute(
        "UPDATE receber_historico SET conta = 0
         WHERE prestador = ?1 AND conta <> 0 AND conta NOT IN (SELECT id FROM receber_grupo WHERE prestador = ?1)",
        [prestador],
    )?;
    Ok(())
}

/// O histórico de uma conta (`conta`) ou de um cliente inteiro (`tomador` e `tomador_nome`), do mais
/// novo para o mais antigo.
fn historico(con: &Connection, prestador: &str, a: &Value) -> Res<Value> {
    let conta = a.get("conta").and_then(Value::as_i64);
    let cliente = so_doc(texto_ou(a, "tomador", ""));
    let nome = texto_ou(a, "tomador_nome", "");
    if conta.is_none() && cliente.is_empty() && nome.is_empty() {
        return Err(Erro::valor("Escolha o cliente."));
    }
    let mut linhas = con
        .prepare_cached(&format!(
            "SELECT id, quando, quem, conta_nome, alvo, acao, detalhe FROM receber_historico
             WHERE prestador = ?1 AND CASE WHEN ?2 IS NULL
                 THEN tomador = ?3 AND (?3 <> '' OR tomador_nome = ?4) ELSE conta = ?2 END
             ORDER BY quando DESC, id DESC LIMIT {}",
            MAX_HISTORICO + 1
        ))?
        .query_map(params![prestador, conta, cliente, nome], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "quando": r.get::<_, String>(1)?, "quem": r.get::<_, String>(2)?,
                "conta": r.get::<_, String>(3)?, "alvo": r.get::<_, String>(4)?,
                "acao": r.get::<_, String>(5)?, "detalhe": r.get::<_, String>(6)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mais = linhas.len() > MAX_HISTORICO;
    linhas.truncate(MAX_HISTORICO);
    Ok(json!({ "linhas": linhas, "mais": mais }))
}

// --------------------------------------------------------------------------------------------- //
// Leitura
// --------------------------------------------------------------------------------------------- //

/// A conta de pagamento. `servico_nome`: o serviço de que ela nasceu, em maiúsculas (em branco: conta de
/// controle). `servico`: o código dele no cadastro, em branco se ele não existe (mais) lá. A linha que
/// guarda o crédito do cliente ([guarda_do_credito]) está na mesma tabela, mas não é uma conta: nenhuma
/// leitura daqui a devolve.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct Conta {
    pub id: i64,
    pub tomador: String,
    pub tomador_nome: String,
    pub servico: String,
    pub servico_nome: String,
    pub nome: String,
    pub criado_em: String,
    pub criado_por: String,
}

impl Conta {
    fn de_servico(&self) -> bool {
        !self.servico_nome.is_empty()
    }
}

const SQL_CONTA: &str = "SELECT id, tomador, tomador_nome, servico, servico_nome, nome,
    criado_em, criado_por FROM receber_grupo";

fn conta_da_linha(r: &rusqlite::Row) -> rusqlite::Result<Conta> {
    Ok(Conta {
        id: r.get(0)?,
        tomador: r.get(1)?,
        tomador_nome: r.get(2)?,
        servico: r.get(3)?,
        servico_nome: r.get(4)?,
        nome: r.get(5)?,
        criado_em: r.get(6)?,
        criado_por: r.get(7)?,
    })
}

fn conta_em(con: &Connection, prestador: &str, id: i64) -> Res<Conta> {
    con.query_row(
        &format!("{SQL_CONTA} WHERE prestador = ?1 AND id = ?2 AND credito = 0"),
        params![prestador, id],
        conta_da_linha,
    )
    .optional()?
    .ok_or_else(|| Erro::valor("Conta de pagamento não encontrada."))
}

/// As contas de um cliente (sem documento, pelo nome dele).
fn contas_do_cliente(con: &Connection, prestador: &str, cliente: &Cliente) -> Res<Vec<Conta>> {
    Ok(con
        .prepare_cached(&format!(
            "{SQL_CONTA} WHERE prestador = ?1 AND tomador = ?2 AND credito = 0
               AND (?2 <> '' OR tomador_nome = ?3)
             ORDER BY id"
        ))?
        .query_map(params![prestador, cliente.documento, cliente.nome], conta_da_linha)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Um lançamento da conta: uma parte do registro de uma nota ou do que foi lançado à mão. O de tipo
/// `credito` é uma parte do crédito do cliente, e `conta` é a guarda dele.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct Mes {
    pub id: i64,
    /// O lançamento feito à mão de que ele é parte: o `id` do primeiro. Com nota, quem junta é ela.
    pub registro_id: i64,
    pub conta: i64,
    /// `devedor` ou `credito`; só importa sem nota.
    pub tipo: String,
    /// O nome do lançamento feito à mão.
    pub descricao: String,
    /// AAAA-MM: a competência da nota ou, sem ela, o mês do vencimento.
    pub referencia: String,
    pub valor: i64,
    pub recebido: i64,
    pub saldo: i64,
    pub vencimento: String,
    /// manual | mensal (uma repetição, com `serie`) | emissao (nasceu de uma nota)
    pub origem: String,
    pub serie: String,
    pub parcela: i64,
    pub parcelas: i64,
    pub nota_chave: String,
    pub nota_numero: String,
    pub observacao: String,
    /// Onde conta: '1' (produção), '2' (homologação) ou em branco (os dois, sem nota vinculada).
    pub ambiente: String,
    /// "NFS-e nº 118, cancelada em 22/12/2026": a pendência, para mostrar.
    pub pendencia_titulo: String,
    /// A nota perdeu o efeito e o lançamento espera a pessoa decidir ([PENDENCIAS]); em branco, não.
    pub pendencia: String,
    /// Quando a nota perdeu o efeito.
    pub pendencia_em: String,
    pub cancelada: bool,
    pub motivo_cancelamento: String,
    /// aberta | vencida | quitada | cancelada | pendencia | credito
    pub situacao: String,
    pub pagamentos: i64,
    pub ultimo_pagamento: String,
    pub criado_em: String,
    pub criado_por: String,
    pub alterado_em: String,
    // Da conta, só para o log.
    #[serde(skip)]
    pub tomador: String,
}

const SQL_MES: &str = "
    SELECT c.id, c.grupo, c.descricao, c.referencia, c.valor,
           COALESCE(SUM(CASE WHEN p.estornado = 0 AND p.credito <> c.id THEN p.valor END), 0),
           c.vencimento, c.origem, c.serie, c.parcela, c.parcelas, c.nota_chave, c.nota_numero,
           c.observacao, c.cancelada, c.motivo_cancelamento,
           COUNT(p.id), COALESCE(MAX(CASE WHEN p.estornado = 0 THEN p.data END), ''),
           c.criado_em, c.criado_por, c.alterado_em, g.tomador, c.ambiente, c.pendencia,
           c.pendencia_em, c.tipo, CASE c.registro WHEN 0 THEN c.id ELSE c.registro END
    FROM receber_conta c
    JOIN receber_grupo g ON g.id = c.grupo
    LEFT JOIN receber_pagamento p ON p.conta = c.id";

impl Mes {
    fn tem_nota(&self) -> bool {
        !self.nota_chave.is_empty()
    }

    fn e_credito(&self) -> bool {
        self.tipo == CREDITO && !self.tem_nota()
    }

    /// O registro de que ele faz parte: "NFS-e nº 118 (homologação)" ou o nome do lançamento.
    fn registro(&self) -> String {
        if !self.tem_nota() {
            return self.descricao.clone();
        }
        let ambiente = if self.ambiente == "2" { " (homologação)" } else { "" };
        format!("{}{ambiente}", nome_da_nota(&self.nota_chave, &self.nota_numero))
    }

    fn mesmo_registro(&self, outro: &Mes) -> bool {
        self.nota_chave == outro.nota_chave && (self.tem_nota() || self.registro_id == outro.registro_id)
    }

    /// Saldo e situação, que saem do resto.
    fn apurar(mut self, hoje: &str) -> Self {
        let falta = (self.valor - self.recebido).max(0);
        self.saldo = if self.cancelada || self.e_credito() { 0 } else { falta };
        self.situacao = if self.cancelada {
            "cancelada"
        } else if !self.pendencia.is_empty() {
            "pendencia"
        } else if self.e_credito() {
            CREDITO
        } else if falta == 0 {
            "quitada"
        } else if self.vencimento.as_str() < hoje {
            "vencida"
        } else {
            "aberta"
        }
        .into();
        if !self.pendencia.is_empty() {
            self.pendencia_titulo = nota_da_pendencia(&self);
        }
        self
    }
}

fn mes_da_linha(r: &rusqlite::Row, hoje: &str) -> rusqlite::Result<Mes> {
    Ok(Mes {
        id: r.get(0)?,
        registro_id: r.get(26)?,
        conta: r.get(1)?,
        tipo: r.get(25)?,
        descricao: r.get(2)?,
        referencia: r.get(3)?,
        valor: r.get(4)?,
        recebido: r.get(5)?,
        saldo: 0,
        situacao: String::new(),
        vencimento: r.get(6)?,
        origem: r.get(7)?,
        serie: r.get(8)?,
        parcela: r.get(9)?,
        parcelas: r.get(10)?,
        nota_chave: r.get(11)?,
        nota_numero: r.get(12)?,
        observacao: r.get(13)?,
        cancelada: r.get::<_, i64>(14)? != 0,
        motivo_cancelamento: r.get(15)?,
        pagamentos: r.get(16)?,
        ultimo_pagamento: r.get(17)?,
        criado_em: r.get(18)?,
        criado_por: r.get(19)?,
        alterado_em: r.get(20)?,
        tomador: r.get(21)?,
        ambiente: r.get(22)?,
        pendencia_titulo: String::new(),
        pendencia: r.get(23)?,
        pendencia_em: r.get(24)?,
    }
    .apurar(hoje))
}


/// A exclusão da conta inteira vale para os lançamentos que a pessoa viu.
fn conferir_lancamentos(con: &Connection, ctx: &Ctx, prestador: &str, conta: i64, vistos: i64) -> Res<()> {
    if meses_da_conta(con, ctx, prestador, conta)?.len() as i64 == vistos {
        return Ok(());
    }
    Err(Erro::valor("Os lançamentos desta conta mudaram depois que a janela abriu. Confira e exclua de novo."))
}

/// O lançamento de uma pendência só muda por ela.
fn fora_das_pendencias(m: &Mes) -> Res<()> {
    if m.pendencia.is_empty() {
        return Ok(());
    }
    Err(Erro::valor(format!(
        "Este lançamento está em PENDÊNCIAS ({}). Resolva a pendência primeiro.",
        nota_da_pendencia(m)
    )))
}

/// O crédito de cliente não se edita, cancela nem exclui como um lançamento de conta.
fn fora_do_credito(m: &Mes) -> Res<()> {
    if m.e_credito() { Err(Erro::valor(SO_EM_GERENCIAR)) } else { Ok(()) }
}

fn mes_em(con: &Connection, ctx: &Ctx, prestador: &str, id: i64) -> Res<Mes> {
    let hoje = ctx.hoje.format("%Y-%m-%d").to_string();
    con.query_row(
        &format!("{SQL_MES} WHERE c.prestador = ?1 AND c.id = ?2 GROUP BY c.id"),
        params![prestador, id],
        |r| mes_da_linha(r, &hoje),
    )
    .optional()?
    .ok_or_else(|| Erro::valor("Lançamento não encontrado."))
}

/// Os lançamentos de uma conta do prestador (recusa a conta que não é dele).
fn meses_da_conta(con: &Connection, ctx: &Ctx, prestador: &str, conta: i64) -> Res<Vec<Mes>> {
    conta_em(con, prestador, conta)?;
    let hoje = ctx.hoje.format("%Y-%m-%d").to_string();
    let mut st = con.prepare_cached(&format!(
        "{SQL_MES} WHERE c.prestador = ?1 AND c.grupo = ?2 GROUP BY c.id ORDER BY c.vencimento, c.id"
    ))?;
    Ok(st
        .query_map(params![prestador, conta], |r| mes_da_linha(r, &hoje))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Os lançamentos que valem de uma nota, do vencimento mais antigo para o mais novo.
fn meses_da_nota(con: &Connection, ctx: &Ctx, prestador: &str, nota: &str) -> Res<Vec<Mes>> {
    let hoje = ctx.hoje.format("%Y-%m-%d").to_string();
    Ok(con
        .prepare_cached(&format!(
            "{SQL_MES} WHERE c.prestador = ?1 AND c.nota_chave = ?2 AND c.cancelada = 0
             GROUP BY c.id ORDER BY c.vencimento, c.id"
        ))?
        .query_map([prestador, nota], |r| mes_da_linha(r, &hoje))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// As partes de um lançamento feito à mão, na mesma ordem (as canceladas também).
fn meses_do_lancamento(con: &Connection, ctx: &Ctx, prestador: &str, registro: i64) -> Res<Vec<Mes>> {
    let hoje = ctx.hoje.format("%Y-%m-%d").to_string();
    Ok(con
        .prepare_cached(&format!(
            "{SQL_MES} WHERE c.prestador = ?1 AND c.nota_chave = '' AND (c.id = ?2 AND c.registro = 0 OR c.registro = ?2)
             GROUP BY c.id ORDER BY c.vencimento, c.id"
        ))?
        .query_map(params![prestador, registro], |r| mes_da_linha(r, &hoje))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

#[derive(Debug, Clone, Serialize)]
struct Pagamento {
    id: i64,
    mes: i64,
    data: String,
    forma: String,
    valor: i64,
    id_transacao: String,
    observacao: String,
    nota_chave: String,
    nota_numero: String,
    estornado: bool,
    estornado_em: String,
    estornado_por: String,
    motivo_estorno: String,
    criado_em: String,
    criado_por: String,
    /// O crédito de onde saiu (o lançamento dele); 0 = dinheiro novo.
    credito: i64,
}

impl Pagamento {
    fn texto(&self) -> String {
        texto_do_pagamento(self.valor, &self.forma, &self.data, &self.id_transacao)
    }
}

fn nome_da_forma(codigo: &str) -> &str {
    match codigo {
        AJUSTE | BAIXA => "Ajuste",
        _ => FORMAS.iter().find(|f| f.0 == codigo).map_or(codigo, |f| f.1),
    }
}

/// "R$ 200,00 (Pix, 10/12/2026, identificador E123)".
fn texto_do_pagamento(valor: i64, forma: &str, data: &str, id_transacao: &str) -> String {
    let forma = nome_da_forma(forma);
    let identificador =
        if id_transacao.is_empty() { String::new() } else { format!(", identificador {id_transacao}") };
    format!("{} ({forma}, {}{identificador})", reais(valor), dia_br(data))
}

const SQL_PAGAMENTO: &str = "SELECT id, conta, data, forma, valor, id_transacao, observacao,
    nota_chave, nota_numero, estornado, estornado_em, estornado_por, motivo_estorno, criado_em,
    criado_por, credito FROM receber_pagamento";

fn pagamento_da_linha(r: &rusqlite::Row) -> rusqlite::Result<Pagamento> {
    Ok(Pagamento {
        id: r.get(0)?,
        mes: r.get(1)?,
        data: r.get(2)?,
        forma: r.get(3)?,
        valor: r.get(4)?,
        id_transacao: r.get(5)?,
        observacao: r.get(6)?,
        nota_chave: r.get(7)?,
        nota_numero: r.get(8)?,
        estornado: r.get::<_, i64>(9)? != 0,
        estornado_em: r.get(10)?,
        estornado_por: r.get(11)?,
        motivo_estorno: r.get(12)?,
        criado_em: r.get(13)?,
        criado_por: r.get(14)?,
        credito: r.get(15)?,
    })
}

/// Tudo do prestador numa resposta só: a tela filtra em memória (trocar o filtro não volta ao banco).
/// `creditos` diz de que cliente é cada guarda de crédito e quanto dele está reservado, por ambiente: os
/// lançamentos dela vêm em `meses`, como os das contas.
pub(crate) fn listar(con: &Connection, ctx: &Ctx, prestador: &str) -> Res<Value> {
    let hoje = ctx.hoje.format("%Y-%m-%d").to_string();
    let contas = con
        .prepare(&format!("{SQL_CONTA} WHERE prestador = ?1 AND credito = 0 ORDER BY id"))?
        .query_map([prestador], conta_da_linha)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let reservas = reservas(con, prestador)?;
    let creditos = con
        .prepare("SELECT id, tomador, tomador_nome FROM receber_grupo WHERE prestador = ?1 AND credito = 1 ORDER BY id")?
        .query_map([prestador], |r| {
            let (tomador, nome) = (r.get::<_, String>(1)?, r.get::<_, String>(2)?);
            let cliente = Cliente { documento: &tomador, nome: &nome };
            let reservado = json!({"1": soma_reservada(&reservas, &cliente, "1"), "2": soma_reservada(&reservas, &cliente, "2")});
            Ok(json!({ "id": r.get::<_, i64>(0)?, "tomador": tomador, "tomador_nome": nome, "reservado": reservado }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let meses = con
        .prepare(&format!(
            "{SQL_MES} WHERE c.prestador = ?1 GROUP BY c.id ORDER BY c.vencimento, c.id"
        ))?
        .query_map([prestador], |r| mes_da_linha(r, &hoje))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let pagamentos = con
        .prepare(&format!("{SQL_PAGAMENTO} WHERE prestador = ?1 ORDER BY data, id"))?
        .query_map([prestador], pagamento_da_linha)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({ "hoje": hoje, "contas": contas, "creditos": creditos, "meses": meses, "pagamentos": pagamentos }))
}

// --------------------------------------------------------------------------------------------- //
// Contas
// --------------------------------------------------------------------------------------------- //

/// O cliente da conta: documento (só dígitos; em branco para quem não tem) e nome.
struct Cliente<'a> {
    documento: &'a str,
    nome: &'a str,
}

/// O serviço do cadastro: o código e o nome.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Servico {
    pub codigo: String,
    pub nome: String,
}

impl Servico {
    /// O nome da conta dele: em maiúsculas e nunca em branco.
    fn nome_da_conta(&self) -> String {
        match (self.nome.trim(), self.codigo.trim()) {
            ("", "") => "SERVIÇO".to_string(),
            ("", codigo) => codigo.to_uppercase(),
            (nome, _) => nome.to_uppercase(),
        }
    }
}

/// O ambiente da nota, como fica no lançamento dela.
fn ambiente_da_nota(teste: bool) -> &'static str {
    if teste { "2" } else { "1" }
}

/// Nome de conta ou de serviço: aparado e em maiúsculas.
fn nome_de_conta(v: &Value, campo_: &str, rotulo: &str) -> Res<String> {
    Ok(campo(v, campo_, MAX_DESCRICAO, rotulo, false)?.to_uppercase())
}

/// O nome pedido ou, se já está em uso, "NOME (2)", "NOME (3)"…
fn nome_livre(usados: &HashSet<String>, nome: &str) -> String {
    if !usados.contains(nome) {
        return nome.to_string();
    }
    (2..).map(|n| format!("{nome} ({n})")).find(|n| !usados.contains(n)).unwrap_or_default()
}

/// Com `servico`, a conta é dele; sem, é de controle.
fn criar_conta(
    con: &Connection, ctx: &Ctx, prestador: &str, cliente: &Cliente, nome: &str,
    servico: Option<&Servico>,
) -> Res<i64> {
    let (codigo, servico_nome) =
        servico.map_or((String::new(), String::new()), |s| (s.codigo.clone(), s.nome_da_conta()));
    con.prepare_cached(
        "INSERT INTO receber_grupo (prestador, tomador, tomador_nome, servico, servico_nome, nome,
             criado_em, criado_por)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?
    .execute(params![
        prestador, cliente.documento, cliente.nome, codigo, servico_nome, nome, ctx.agora, ctx.quem
    ])?;
    let id = con.last_insert_rowid();
    anotar(con, ctx, prestador, id, "", "Conta criada", &origem_da_conta(&servico_nome))?;
    Ok(id)
}

/// Como o histórico conta de onde a conta veio.
fn origem_da_conta(servico_nome: &str) -> String {
    if servico_nome.is_empty() { "Conta de controle".into() } else { format!("Serviço: {servico_nome}") }
}

/// Em que conta ficam as notas de um serviço.
#[derive(Debug, Clone, PartialEq)]
enum ContaDoServico {
    Existente(Conta),
    /// Nenhuma: nasce com este nome.
    Nova(String),
}

/// A mesma resposta para a janela Vincular pagamento (que mostra o nome) e para a emissão (que grava). A
/// conta dele é achada pelo código do cadastro ou, sem um (cliente sem cadastro, serviço excluído e
/// cadastrado de novo), pelo nome do serviço. A conta de controle nunca serve, mesmo com o nome igual.
fn conta_do_servico(
    con: &Connection, prestador: &str, cliente: &Cliente, servico: &Servico,
) -> Res<ContaDoServico> {
    let contas = contas_do_cliente(con, prestador, cliente)?;
    let nome = servico.nome_da_conta();
    let do_cadastro = !cliente.documento.is_empty() && !servico.codigo.is_empty();
    let achada = contas
        .iter()
        .find(|c| do_cadastro && c.servico == servico.codigo)
        .or_else(|| contas.iter().find(|c| c.servico.is_empty() && c.servico_nome == nome));
    Ok(match achada {
        Some(c) => ContaDoServico::Existente(c.clone()),
        None => ContaDoServico::Nova(nome_livre(
            &contas.into_iter().map(|c| c.nome).collect(),
            &nome,
        )),
    })
}

/// A conta do serviço, criada se for o caso. Só cliente com documento tem cadastro: sem ele, a conta fica
/// com o nome do serviço e sem o código.
fn abrir_conta_do_servico(
    con: &Connection, ctx: &Ctx, prestador: &str, cliente: &Cliente, servico: &Servico,
) -> Res<i64> {
    let codigo = if cliente.documento.is_empty() { "" } else { servico.codigo.as_str() };
    match conta_do_servico(con, prestador, cliente, servico)? {
        ContaDoServico::Existente(c) => {
            if c.servico != codigo {
                con.execute(
                    "UPDATE receber_grupo SET servico = ?3 WHERE prestador = ?1 AND id = ?2",
                    params![prestador, c.id, codigo],
                )?;
            }
            Ok(c.id)
        }
        ContaDoServico::Nova(nome) => {
            let servico = Servico { codigo: codigo.into(), nome: servico.nome_da_conta() };
            criar_conta(con, ctx, prestador, cliente, &nome, Some(&servico))
        }
    }
}

/// A conta de controle com este nome, criada se ainda não existe.
fn conta_de_controle(
    con: &Connection, ctx: &Ctx, prestador: &str, cliente: &Cliente, nome: &str,
) -> Res<i64> {
    let contas = contas_do_cliente(con, prestador, cliente)?;
    let nome = nome.to_uppercase();
    if let Some(c) = contas.iter().find(|c| !c.de_servico() && c.nome == nome) {
        return Ok(c.id);
    }
    let nome = nome_livre(&contas.into_iter().map(|c| c.nome).collect(), &nome);
    criar_conta(con, ctx, prestador, cliente, &nome, None)
}

/// Cria (sem `id`) uma conta de controle ou muda o nome de uma conta (`de`: o que a tela mostrava). O nome
/// fica em maiúsculas e não repete o de outra conta do mesmo cliente.
pub(crate) fn salvar_conta_em(con: &Connection, ctx: &Ctx, prestador: &str, c: &Value) -> Res<Value> {
    let nome = nome_de_conta(c, "nome", "Nome da conta")?;
    if nome.is_empty() {
        return Err(Erro::valor("Informe o nome da conta."));
    }
    let atual = c
        .get("id")
        .and_then(Value::as_i64)
        .map(|id| conta_em(con, prestador, id))
        .transpose()?;
    if let Some(a) = &atual
        && a.nome != texto_ou(c, "de", "")
    {
        return Err(Erro::valor(format!(
            "O nome desta conta mudou depois que a janela abriu e agora é {}. Feche e abra Editar nome de novo.", a.nome
        )));
    }
    let (documento, nome_cliente) = match &atual {
        Some(a) => (a.tomador.clone(), a.tomador_nome.clone()),
        None => (
            so_doc(c.get("tomador").and_then(Value::as_str).unwrap_or("")),
            campo(c, "tomador_nome", MAX_NOME, "Cliente", false)?,
        ),
    };
    if nome_cliente.is_empty() {
        return Err(Erro::valor("Escolha o cliente."));
    }
    let cliente = Cliente { documento: &documento, nome: &nome_cliente };
    let id_atual = atual.as_ref().map(|a| a.id);
    if contas_do_cliente(con, prestador, &cliente)?.iter().any(|o| Some(o.id) != id_atual && o.nome == nome) {
        return Err(Erro::valor("Este cliente já tem uma conta de pagamento com este nome."));
    }
    let id = match &atual {
        Some(a) => {
            if a.nome != nome {
                con.execute(
                    "UPDATE receber_grupo SET nome = ?3 WHERE prestador = ?1 AND id = ?2",
                    params![prestador, a.id, nome],
                )?;
                let mudou = diferencas(&[("nome", a.nome.clone(), nome.clone())]);
                anotar(con, ctx, prestador, a.id, "", "Conta alterada", &mudou)?;
            }
            a.id
        }
        None => criar_conta(con, ctx, prestador, &cliente, &nome, None)?,
    };
    registro::info(
        LOG,
        &format!(
            "Conta de pagamento {id} {}: cliente={} (prestador={}).",
            if atual.is_some() { "alterada" } else { "de controle criada" },
            mascarar(&documento), mascarar(prestador)
        ),
    );
    Ok(json!({ "conta": id, "nome": nome }))
}

/// Em que conta de controle entra o saldo devedor novo.
fn conta_do_lancamento(con: &Connection, prestador: &str, m: &Value) -> Res<Conta> {
    let Some(id) = m.get("conta").and_then(Value::as_i64) else {
        return Err(Erro::valor("Escolha a conta de pagamento."));
    };
    let conta = conta_em(con, prestador, id)?;
    if conta.de_servico() {
        return Err(Erro::valor(format!(
            "A conta \"{}\" é de um serviço: os lançamentos dela vêm das notas emitidas. Use uma conta de controle.",
            conta.nome
        )));
    }
    Ok(conta)
}

/// O nome do lançamento feito à mão.
fn nome_do_lancamento(v: &Value, campo_: &str) -> Res<String> {
    let nome = campo(v, campo_, MAX_DESCRICAO, "Nome do lançamento", false)?;
    if nome.is_empty() { Err(Erro::valor("Informe o nome do lançamento.")) } else { Ok(nome) }
}

/// Muda o nome de um lançamento feito à mão: `{lancamento, de, nome}`, em que `de` é o nome que a tela
/// mostrava. O valor e os vencimentos dele são com [salvar_registro_em].
pub(crate) fn renomear_em(con: &Connection, ctx: &Ctx, prestador: &str, a: &Value) -> Res<Value> {
    let nome = nome_do_lancamento(a, "nome")?;
    let id = inteiro(a, "lancamento")?;
    let meses = meses_do_lancamento(con, ctx, prestador, id)?;
    let Some(m) = meses.first() else { return Err(Erro::valor("Lançamento não encontrado.")) };
    fora_do_credito(m)?;
    if meses.iter().all(|m| m.cancelada) {
        return Err(Erro::valor("Este lançamento está cancelado. Reabra para editar o nome."));
    }
    if m.descricao != texto_ou(a, "de", "") {
        return Err(Erro::valor(format!(
            "O nome deste lançamento mudou depois que a janela abriu e agora é {}. Feche e abra Editar nome de novo.",
            m.descricao
        )));
    }
    if m.descricao != nome {
        // Sem mexer em `alterado_em`: quem está com Gerenciar pagamentos aberto pode salvar.
        for parte in &meses {
            con.execute(
                "UPDATE receber_conta SET descricao = ?3 WHERE prestador = ?1 AND id = ?2",
                params![prestador, parte.id, nome],
            )?;
        }
        let mudou = diferencas(&[("nome", m.descricao.clone(), nome.clone())]);
        anotar(con, ctx, prestador, m.conta, &nome, "Lançamento alterado", &mudou)?;
        registro::info(
            LOG,
            &format!(
                "Nome do lançamento {id} alterado: cliente={} (prestador={}).",
                mascarar(&m.tomador), mascarar(prestador)
            ),
        );
    }
    Ok(json!({ "conta": m.conta, "nome": nome }))
}

/// Lança à mão, numa conta de controle, um saldo devedor ou uma repetição mensal dele (de 2 a 60, cada mês
/// num registro). O que já foi lançado muda em [salvar_registro_em] e [renomear_em]; o crédito de cliente é
/// com [incluir_credito_em].
pub(crate) fn salvar_mes_em(
    con: &Connection, ctx: &Ctx, prestador: &str, m: &Value, repetir: i64,
) -> Res<Value> {
    // Uma tela anterior a 23/12/2026 ainda edita por aqui: não pode virar um lançamento repetido.
    if m.get("id").is_some_and(|id| !id.is_null()) {
        return Err(Erro::valor("Para mudar um lançamento, use Gerenciar pagamentos ou Editar nome."));
    }
    let descricao = nome_do_lancamento(m, "descricao")?;
    let valor = centavos(m.get("valor").unwrap_or(&Value::Null), "Valor")?;
    let vencimento = data(
        m.get("vencimento").and_then(Value::as_str).unwrap_or(""),
        "Data de vencimento",
    )?;
    let observacao = campo(m, "observacao", MAX_OBSERVACAO, "Observações", true)?;

    let n = match repetir {
        ..=1 => 1,
        2..=MAX_REPETICOES => repetir,
        _ => {
            return Err(Erro::valor(format!(
                "A repetição mensal vai de 2 a {MAX_REPETICOES} meses."
            )));
        }
    };
    let conta = conta_do_lancamento(con, prestador, m)?;
    let mut ids = Vec::new();
    for i in 0..n {
        let dia = mais_meses(vencimento, i)?;
        con.execute(
            "INSERT INTO receber_conta (prestador, grupo, descricao, referencia, valor, vencimento,
                 origem, parcela, parcelas, observacao, criado_em, criado_por)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                prestador, conta.id, descricao, dia.format("%Y-%m").to_string(), valor,
                dia.format("%Y-%m-%d").to_string(),
                if n > 1 { "mensal" } else { "manual" },
                if n > 1 { i + 1 } else { 0 },
                if n > 1 { n } else { 0 },
                observacao, ctx.agora, ctx.quem
            ],
        )?;
        ids.push(con.last_insert_rowid());
    }
    let mut detalhe = format!("Saldo devedor de {}, vencimento {}", reais(valor), vencimento.format("%d/%m/%Y"));
    if n > 1 {
        // a série é identificada pelo primeiro lançamento
        let serie = format!("S{}", ids[0]);
        for id in &ids {
            con.execute("UPDATE receber_conta SET serie = ?1 WHERE id = ?2", params![serie, id])?;
        }
        detalhe = format!("{detalhe}, repetido por {n} meses");
    }
    anotar(con, ctx, prestador, conta.id, &descricao, "Lançamento incluído", &detalhe)?;
    registro::info(
        LOG,
        &format!(
            "Conta de pagamento {}: {n} lançamento(s) de {}, a partir de {vencimento}, cliente={} (prestador={}).",
            conta.id, reais(valor), mascarar(&conta.tomador), mascarar(prestador)
        ),
    );
    Ok(json!({ "conta": conta.id, "ids": ids }))
}

// --------------------------------------------------------------------------------------------- //
// Crédito de cliente
// --------------------------------------------------------------------------------------------- //

/// Onde ficam os créditos de um cliente: uma linha sem nome de `receber_grupo` (`credito` = 1), que não é
/// conta de pagamento. Nasce no primeiro crédito dele.
fn guarda_do_credito(con: &Connection, ctx: &Ctx, prestador: &str, cliente: &Cliente) -> Res<i64> {
    let atual = con
        .prepare_cached(
            "SELECT id FROM receber_grupo
             WHERE prestador = ?1 AND tomador = ?2 AND credito = 1 AND (?2 <> '' OR tomador_nome = ?3)
             ORDER BY id LIMIT 1",
        )?
        .query_row(params![prestador, cliente.documento, cliente.nome], |r| r.get(0))
        .optional()?;
    if let Some(id) = atual {
        return Ok(id);
    }
    con.execute(
        "INSERT INTO receber_grupo (prestador, tomador, tomador_nome, nome, credito, criado_em, criado_por)
         VALUES (?1, ?2, ?3, '', 1, ?4, ?5)",
        params![prestador, cliente.documento, cliente.nome, ctx.agora, ctx.quem],
    )?;
    Ok(con.last_insert_rowid())
}

/// Uma parte do crédito do cliente que ainda tem o que usar.
#[derive(Debug, Clone, PartialEq)]
struct CreditoLivre {
    id: i64,
    /// A guarda onde ela está.
    guarda: i64,
    nome: String,
    ambiente: String,
    disponivel: i64,
}

/// Quanto de um crédito já saiu (usado em notas e em saldos devedores, ou descontado à mão) num ambiente. A
/// nota de homologação não gasta o crédito de produção, e a de produção não gasta o de homologação.
const SQL_USADO: &str = "(SELECT COALESCE(SUM(u.valor), 0) FROM receber_pagamento u
    JOIN receber_conta d ON d.id = u.conta
    WHERE u.credito = c.id AND u.estornado = 0 AND d.ambiente IN ('', ?3))";

/// O ambiente em que um lançamento gasta crédito: o dele ou, sem nota, o de produção.
fn ambiente_do_credito(ambiente: &str) -> &'static str {
    ambiente_da_nota(ambiente == "2")
}

/// Os créditos do cliente com saldo, do mais antigo para o mais novo: é nesta ordem que são usados.
fn creditos_do_cliente(
    con: &Connection, prestador: &str, cliente: &Cliente, ambiente: &str,
) -> Res<Vec<CreditoLivre>> {
    let creditos = con
        .prepare_cached(&format!(
            "SELECT c.id, c.descricao, c.grupo, c.ambiente,
                    (SELECT COALESCE(SUM(p.valor), 0) FROM receber_pagamento p
                     WHERE p.conta = c.id AND p.estornado = 0 AND p.credito = 0) - {SQL_USADO}
             FROM receber_conta c JOIN receber_grupo g ON g.id = c.grupo
             WHERE c.prestador = ?1 AND c.tipo = 'credito' AND c.nota_chave = '' AND c.cancelada = 0
               AND c.ambiente IN ('', ?3) AND g.tomador = ?2 AND (?2 <> '' OR g.tomador_nome = ?4)
             ORDER BY c.vencimento, c.id"
        ))?
        .query_map(params![prestador, cliente.documento, ambiente, cliente.nome], |r| {
            Ok(CreditoLivre {
                id: r.get(0)?,
                nome: r.get(1)?,
                guarda: r.get(2)?,
                ambiente: r.get(3)?,
                disponivel: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(creditos.into_iter().filter(|c| c.disponivel > 0).collect())
}

/// O crédito que uma nota em emissão vai usar: o vínculo está guardado, e a resposta da SEFIN ainda não
/// chegou. Vira uso quando os pagamentos entram na nota e some se ela for recusada.
struct Reserva {
    tomador: String,
    nome: String,
    ambiente: &'static str,
    valor: i64,
}

/// Todas as do prestador (a tabela só tem as emissões em andamento).
fn reservas(con: &Connection, prestador: &str) -> Res<Vec<Reserva>> {
    let linhas = con
        .prepare_cached("SELECT tomador, ambiente, pedido FROM receber_vinculo WHERE prestador = ?1")?
        .query_map([prestador], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    linhas
        .into_iter()
        .map(|(tomador, ambiente, pedido)| {
            let pedido: PedidoEmissao = serde_json::from_str(&pedido)?;
            Ok(Reserva {
                tomador,
                valor: pedido.do_credito(),
                nome: pedido.tomador_nome,
                ambiente: ambiente_da_nota(ambiente != "1"),
            })
        })
        .collect()
}

fn soma_reservada(reservas: &[Reserva], cliente: &Cliente, ambiente: &str) -> i64 {
    reservas
        .iter()
        .filter(|r| r.ambiente == ambiente && r.tomador == cliente.documento)
        .filter(|r| !r.tomador.is_empty() || r.nome == cliente.nome)
        .map(|r| r.valor)
        .sum()
}

/// O que o cliente tem para usar: o crédito dele menos o que está reservado para notas em emissão.
fn credito_disponivel(con: &Connection, prestador: &str, cliente: &Cliente, ambiente: &str) -> Res<i64> {
    let tem: i64 = creditos_do_cliente(con, prestador, cliente, ambiente)?.iter().map(|c| c.disponivel).sum();
    Ok((tem - soma_reservada(&reservas(con, prestador)?, cliente, ambiente)).max(0))
}

/// Recusa o pagamento que usa mais crédito do que o cliente tem.
fn conferir_credito(
    con: &Connection, prestador: &str, cliente: &Cliente, ambiente: &str, pedido: i64,
) -> Res<()> {
    let disponivel = credito_disponivel(con, prestador, cliente, ambiente)?;
    if pedido <= disponivel {
        return Ok(());
    }
    let reservado = soma_reservada(&reservas(con, prestador)?, cliente, ambiente);
    let reserva = if reservado > 0 {
        format!(" Outros {} estão reservados para uma nota que está sendo emitida.", reais(reservado))
    } else {
        String::new()
    };
    Err(Erro::valor(format!(
        "O crédito de cliente disponível é de {}, e o pagamento usa {}.{reserva}", reais(disponivel), reais(pedido)
    )))
}

/// O crédito ainda é o que a tela mostrava (`de`).
fn conferir_visto(atual: i64, a: &Value) -> Res<()> {
    if atual == inteiro(a, "de")? {
        return Ok(());
    }
    Err(Erro::valor(format!(
        "O crédito mudou depois que a janela abriu e agora é de {}. Feche e abra a janela de novo.", reais(atual)
    )))
}

/// O cliente do pedido da tela: documento e nome.
fn cliente_do_pedido(a: &Value) -> Res<(String, String)> {
    let nome = campo(a, "tomador_nome", MAX_NOME, "Cliente", false)?;
    if nome.is_empty() {
        return Err(Erro::valor("Escolha o cliente."));
    }
    Ok((so_doc(texto_ou(a, "tomador", "")), nome))
}

/// Põe uma parte nova no crédito do cliente: um lançamento já recebido, com a data e a forma do pagamento.
fn lancar_credito(
    con: &Connection, ctx: &Ctx, prestador: &str, cliente: &Cliente, pago: &NovoPagamento,
) -> Res<()> {
    let guarda = guarda_do_credito(con, ctx, prestador, cliente)?;
    let mes: String = pago.data.chars().take(7).collect();
    con.execute(
        "INSERT INTO receber_conta (prestador, grupo, tipo, descricao, referencia, valor, vencimento,
             origem, observacao, criado_em, criado_por)
         VALUES (?1, ?2, 'credito', ?3, ?4, ?5, ?6, 'manual', ?7, ?8, ?9)",
        params![
            prestador, guarda, CREDITO_DE_CLIENTE, mes, pago.valor, pago.data, pago.observacao, ctx.agora, ctx.quem
        ],
    )?;
    con.execute(
        "INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, id_transacao,
             criado_em, criado_por) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            con.last_insert_rowid(), prestador, pago.data, pago.forma, pago.valor, pago.id_transacao, ctx.agora,
            ctx.quem
        ],
    )?;
    Ok(())
}

/// Tira do crédito do cliente, do mais antigo para o mais novo, sem ser num pagamento. O crédito vale nos
/// dois ambientes: visto de homologação, o que já foi usado em produção não se tira.
fn tirar_do_credito(
    con: &Connection, ctx: &Ctx, prestador: &str, cliente: &Cliente, ambiente: &str, saida: &NovoPagamento,
) -> Res<()> {
    let em_producao: HashMap<i64, i64> =
        creditos_do_cliente(con, prestador, cliente, "1")?.into_iter().map(|c| (c.id, c.disponivel)).collect();
    let mut livre_em_producao = credito_disponivel(con, prestador, cliente, "1")?;
    let mut falta = saida.valor;
    let mut partes = Vec::new();
    for c in creditos_do_cliente(con, prestador, cliente, ambiente)? {
        let dos_dois = c.ambiente.is_empty();
        let limite =
            if dos_dois { em_producao.get(&c.id).copied().unwrap_or(0).min(livre_em_producao) } else { i64::MAX };
        let parte = falta.min(c.disponivel).min(limite);
        if parte > 0 {
            falta -= parte;
            if dos_dois {
                livre_em_producao -= parte;
            }
            partes.push((c.id, parte));
        }
    }
    if falta > 0 {
        return Err(Erro::valor(format!(
            "Uma parte deste crédito já foi usada em produção ou está reservada: dá para descontar até {}.",
            reais(saida.valor - falta)
        )));
    }
    for (id, parte) in partes {
        con.execute(
            "INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, id_transacao, observacao,
                 credito, criado_em, criado_por) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?1, ?8, ?9)",
            params![
                id, prestador, saida.data, saida.forma, parte, saida.id_transacao, saida.observacao, ctx.agora,
                ctx.quem
            ],
        )?;
    }
    Ok(())
}

/// Conta no histórico do cliente o que mudou no crédito dele e quanto ficou.
fn credito_mudou(
    con: &Connection, ctx: &Ctx, prestador: &str, cliente: &Cliente, ambiente: &str, acao: &str, detalhe: &str,
) -> Res<Value> {
    let guarda = guarda_do_credito(con, ctx, prestador, cliente)?;
    let disponivel = credito_disponivel(con, prestador, cliente, ambiente)?;
    anotar(con, ctx, prestador, guarda, CREDITO_DE_CLIENTE, acao, detalhe)?;
    registro::info(
        LOG,
        &format!(
            "{acao}: agora são {} de crédito, cliente={} (prestador={}).",
            reais(disponivel), mascarar(cliente.documento), mascarar(prestador)
        ),
    );
    Ok(json!({ "disponivel": disponivel }))
}

/// Soma ao crédito do cliente o que ele pagou antecipado: `{tomador, tomador_nome, homologacao, de, valor,
/// data, forma, id_transacao?, observacao?}`, em que `de` é o crédito que a tela mostrava.
pub(crate) fn incluir_credito_em(con: &Connection, ctx: &Ctx, prestador: &str, a: &Value) -> Res<Value> {
    let (documento, nome) = cliente_do_pedido(a)?;
    let cliente = Cliente { documento: &documento, nome: &nome };
    let lista = ler_pagamentos(&json!([a]), ctx.hoje)?;
    let [pago] = lista.as_slice() else { return Err(Erro::valor("Informe o pagamento.")) };
    if pago.forma == CREDITO {
        return Err(Erro::valor("Escolha como o cliente pagou o crédito."));
    }
    let ambiente = ambiente_da_nota(logico(a, "homologacao"));
    conferir_visto(credito_disponivel(con, prestador, &cliente, ambiente)?, a)?;
    lancar_credito(con, ctx, prestador, &cliente, pago)?;
    credito_mudou(con, ctx, prestador, &cliente, ambiente, "Crédito incluído", &pago.texto())
}

/// Tira uma parte do crédito do cliente, ou ele todo (devolvido, usado num acerto por fora, engano). Nunca
/// soma nem passa do que ele tem: `{tomador, tomador_nome, homologacao, de, valor, forma, id_transacao?,
/// motivo}`, em que `de` é o crédito que a tela mostrava e `forma`, como o valor voltou para o cliente
/// ([AJUSTE]: não voltou).
pub(crate) fn descontar_credito_em(con: &Connection, ctx: &Ctx, prestador: &str, a: &Value) -> Res<Value> {
    let forma = texto_ou(a, "forma", "");
    if forma == CREDITO || !(forma == AJUSTE || FORMAS.iter().any(|(c, _)| *c == forma)) {
        return Err(Erro::valor("Escolha a forma do desconto."));
    }
    let saida = NovoPagamento {
        data: ctx.hoje.format("%Y-%m-%d").to_string(),
        forma: forma.into(),
        valor: centavos(a.get("valor").unwrap_or(&Value::Null), "Valor a descontar")?,
        id_transacao: campo(a, "id_transacao", MAX_ID_TRANSACAO, "Identificador da transação", false)?,
        observacao: motivo(texto_ou(a, "motivo", ""), "do desconto")?,
    };
    let (documento, nome) = cliente_do_pedido(a)?;
    let cliente = Cliente { documento: &documento, nome: &nome };
    let ambiente = ambiente_da_nota(logico(a, "homologacao"));
    let atual = credito_disponivel(con, prestador, &cliente, ambiente)?;
    conferir_visto(atual, a)?;
    if saida.valor > atual {
        return Err(Erro::valor(format!(
            "O cliente tem {} de crédito: não dá para descontar {}.", reais(atual), reais(saida.valor)
        )));
    }
    tirar_do_credito(con, ctx, prestador, &cliente, ambiente, &saida)?;
    let detalhe =
        format!("{}; ficam {}. Motivo: {}", saida.texto(), reais(atual - saida.valor), saida.observacao);
    credito_mudou(con, ctx, prestador, &cliente, ambiente, "Crédito descontado", &detalhe)
}

/// O que cancelar, reabrir ou excluir: um lançamento, vários (de uma vez ou nenhum) ou uma conta de
/// pagamento inteira.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Alvo {
    Mes(i64),
    Meses(Vec<i64>),
    Conta(i64),
}

impl std::fmt::Display for Alvo {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Alvo::Mes(id) => write!(f, "lançamento {id}"),
            Alvo::Meses(ids) => write!(f, "{} lançamentos escolhidos", ids.len()),
            Alvo::Conta(id) => write!(f, "conta de pagamento {id}"),
        }
    }
}

impl Alvo {
    fn ler(a: &Value) -> Res<Self> {
        if let Some(id) = a.get("conta").and_then(Value::as_i64) {
            return Ok(Alvo::Conta(id));
        }
        if let Some(lista) = a.get("meses").and_then(Value::as_array) {
            let mut ids: Vec<i64> = lista.iter().filter_map(Value::as_i64).collect();
            if ids.is_empty() || ids.len() != lista.len() || ids.len() > MAX_LOTE {
                return Err(Erro::valor(format!("Escolha de 1 a {MAX_LOTE} lançamentos.")));
            }
            ids.sort_unstable();
            ids.dedup();
            return Ok(Alvo::Meses(ids));
        }
        Ok(Alvo::Mes(inteiro(a, "mes")?))
    }

    fn conta_inteira(&self) -> bool {
        matches!(self, Alvo::Conta(_))
    }

    /// Os lançamentos dele. Escolhidos um a um, nenhum pode estar em PENDÊNCIAS nem ser do crédito.
    fn meses(&self, con: &Connection, ctx: &Ctx, prestador: &str) -> Res<Vec<Mes>> {
        let ids = match self {
            Alvo::Mes(id) => std::slice::from_ref(id),
            Alvo::Meses(ids) => ids.as_slice(),
            Alvo::Conta(id) => return meses_da_conta(con, ctx, prestador, *id),
        };
        let meses = ids.iter().map(|id| mes_em(con, ctx, prestador, *id)).collect::<Res<Vec<_>>>()?;
        meses.iter().try_for_each(|m| fora_das_pendencias(m).and_then(|()| fora_do_credito(m)))?;
        Ok(meses)
    }
}

/// Cancela um lançamento ou desativa uma conta: os lançamentos em aberto são cancelados, e o que já foi
/// recebido continua como está.
pub(crate) fn cancelar_em(
    con: &Connection, ctx: &Ctx, prestador: &str, alvo: &Alvo, motivo_: &str,
) -> Res<Value> {
    let motivo = motivo(motivo_, "do cancelamento")?;
    let mut meses = alvo.meses(con, ctx, prestador)?;
    if alvo.conta_inteira() {
        meses.retain(|m| m.saldo > 0 && m.pendencia.is_empty());
        if meses.is_empty() {
            return Err(Erro::valor("Esta conta não tem lançamento em aberto para desativar."));
        }
    } else if meses.iter().any(|m| m.cancelada) {
        return Err(Erro::valor(if meses.len() == 1 {
            "Este lançamento já está cancelado."
        } else {
            "Há lançamentos já cancelados entre os escolhidos."
        }));
    }

    let ids: Vec<i64> = meses.iter().map(|m| m.id).collect();
    for i in &ids {
        con.execute(
            "UPDATE receber_conta SET cancelada = 1, motivo_cancelamento = ?3, alterado_em = ?4
             WHERE prestador = ?1 AND id = ?2",
            params![prestador, i, motivo, ctx.agora],
        )?;
    }
    if let Alvo::Conta(id) = alvo {
        anotar(con, ctx, prestador, *id, "", "Conta desativada", &format!("Motivo: {motivo}"))?;
    }
    anotar_registros(con, ctx, prestador, &meses, "Lançamento cancelado", |valor| {
        format!("{}. Motivo: {motivo}", reais(valor))
    })?;
    registro::info(
        LOG,
        &format!(
            "{} em Pagamentos, {alvo}: {} lançamento(s) cancelado(s) (prestador={}).",
            if alvo.conta_inteira() { "Desativação" } else { "Cancelamento" },
            ids.len(), mascarar(prestador)
        ),
    );
    Ok(json!({ "ids": ids }))
}

/// Reabre um lançamento cancelado ou reativa uma conta (os lançamentos cancelados dela voltam).
pub(crate) fn reabrir_em(con: &Connection, ctx: &Ctx, prestador: &str, alvo: &Alvo) -> Res<Value> {
    let mut meses = alvo.meses(con, ctx, prestador)?;
    if alvo.conta_inteira() {
        meses.retain(|m| m.cancelada);
        if meses.is_empty() {
            return Err(Erro::valor("Esta conta não tem lançamento cancelado para reativar."));
        }
    } else if meses.iter().any(|m| !m.cancelada) {
        return Err(Erro::valor(if meses.len() == 1 {
            "Este lançamento não está cancelado."
        } else {
            "Há lançamentos que não estão cancelados entre os escolhidos."
        }));
    }

    let ids: Vec<i64> = meses.iter().map(|m| m.id).collect();
    for i in &ids {
        con.execute(
            "UPDATE receber_conta SET cancelada = 0, motivo_cancelamento = '', alterado_em = ?3
             WHERE prestador = ?1 AND id = ?2",
            params![prestador, i, ctx.agora],
        )?;
    }
    if let Alvo::Conta(id) = alvo {
        anotar(con, ctx, prestador, *id, "", "Conta reativada", "")?;
    }
    anotar_registros(con, ctx, prestador, &meses, "Lançamento reaberto", reais)?;
    registro::info(
        LOG,
        &format!(
            "{} em Pagamentos, {alvo}: {} lançamento(s) (prestador={}).",
            if alvo.conta_inteira() { "Reativação" } else { "Reabertura" },
            ids.len(), mascarar(prestador)
        ),
    );
    Ok(json!({ "ids": ids }))
}

/// Só o que não tem nada recebido: com um pagamento valendo, estorna-se antes (com motivo) ou
/// cancela-se. Os pagamentos já estornados saem junto com o lançamento. A conta continua, mesmo sem
/// lançamento nenhum, até a pessoa excluí-la. A de um serviço do cadastro só sai com ele.
pub(crate) fn excluir_em(con: &Connection, ctx: &Ctx, prestador: &str, alvo: &Alvo) -> Res<Value> {
    if let Alvo::Conta(id) = alvo
        && !conta_em(con, prestador, *id)?.servico.is_empty()
    {
        return Err(Erro::valor("Esta conta é de um serviço do cadastro do cliente e existe enquanto ele existir."));
    }
    let meses = alvo.meses(con, ctx, prestador)?;
    if meses.iter().any(|m| !m.pendencia.is_empty()) {
        return Err(Erro::valor(
            "Há lançamentos desta conta em PENDÊNCIAS. Resolva as pendências antes de excluir a conta.",
        ));
    }
    let com_recebido = meses.iter().filter(|m| m.recebido > 0).count();
    if com_recebido > 0 {
        return Err(Erro::valor(match alvo {

            Alvo::Conta(_) => {
                "Esta conta tem pagamentos recebidos. Estorne os pagamentos antes de excluir, ou desative a conta.".to_string()
            }
            Alvo::Meses(ids) if ids.len() > 1 => format!(
                "Lançamentos escolhidos com pagamentos recebidos: {com_recebido}. Estorne os pagamentos antes de excluir, ou cancele os lançamentos."
            ),
            _ => {
                "Este lançamento tem pagamentos recebidos. Estorne os pagamentos antes de excluir, ou cancele o lançamento.".to_string()
            }
        }));
    }
    anotar_registros(con, ctx, prestador, &meses, "Lançamento excluído", reais)?;
    let ids: Vec<i64> = meses.iter().map(|m| m.id).collect();
    let mut estornos = 0;
    for i in &ids {
        estornos += con.execute(
            "DELETE FROM receber_pagamento WHERE prestador = ?1 AND conta = ?2 AND estornado = 1",
            params![prestador, i],
        )?;

        con.execute(
            "DELETE FROM receber_conta WHERE prestador = ?1 AND id = ?2
               AND NOT EXISTS (SELECT 1 FROM receber_pagamento WHERE conta = ?2)",
            params![prestador, i],
        )?;
    }
    if let Alvo::Conta(id) = alvo {
        anotar(con, ctx, prestador, *id, "", "Conta excluída", "")?;
        con.execute(
            "DELETE FROM receber_grupo WHERE prestador = ?1 AND id = ?2
               AND NOT EXISTS (SELECT 1 FROM receber_conta WHERE grupo = ?2)",
            params![prestador, id],
        )?;
        soltar_historico(con, prestador)?;
    }
    registro::info(
        LOG,
        &format!(
            "Exclusão em Pagamentos, {alvo}: {} lançamento(s) e {estornos} pagamento(s) já estornado(s) (prestador={}).",
            ids.len(), mascarar(prestador)
        ),
    );
    Ok(json!({ "ids": ids, "estornos": estornos }))
}

// --------------------------------------------------------------------------------------------- //
// Pagamentos
// --------------------------------------------------------------------------------------------- //

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NovoPagamento {
    pub data: String,
    pub forma: String,
    pub valor: i64,
    pub id_transacao: String,
    pub observacao: String,
}

impl NovoPagamento {
    fn texto(&self) -> String {
        texto_do_pagamento(self.valor, &self.forma, &self.data, &self.id_transacao)
    }
}

/// Lista de pagamentos da tela: `[{data, forma, valor (centavos), id_transacao?, observacao?}]`.
pub(crate) fn ler_pagamentos(v: &Value, hoje: NaiveDate) -> Res<Vec<NovoPagamento>> {
    let lista = match v {
        Value::Null => return Ok(Vec::new()),
        Value::Array(l) => l,
        _ => return Err(Erro::valor("Lista de pagamentos inválida.")),
    };
    if lista.len() > MAX_PAGAMENTOS {
        return Err(Erro::valor(format!("No máximo {MAX_PAGAMENTOS} pagamentos de uma vez.")));
    }
    let mut out = Vec::with_capacity(lista.len());
    for (i, p) in lista.iter().enumerate() {
        let rotulo = format!("Pagamento nº {}", i + 1);
        let dia = data(p.get("data").and_then(Value::as_str).unwrap_or(""), &format!("{rotulo}: data"))?;
        if dia > hoje {
            return Err(Erro::valor(format!("{rotulo}: a data não pode ser posterior a hoje.")));
        }
        let forma = p.get("forma").and_then(Value::as_str).unwrap_or("");
        if !FORMAS.iter().any(|(c, _)| *c == forma) {
            return Err(Erro::valor(format!("{rotulo}: escolha a forma de pagamento.")));
        }
        out.push(NovoPagamento {
            data: dia.format("%Y-%m-%d").to_string(),
            forma: forma.into(),
            valor: centavos(p.get("valor").unwrap_or(&Value::Null), &rotulo)?,
            id_transacao: campo(p, "id_transacao", MAX_ID_TRANSACAO, &format!("{rotulo}: identificador"), false)?,
            observacao: campo(p, "observacao", MAX_OBSERVACAO, &format!("{rotulo}: observação"), true)?,
        });
    }
    Ok(out)
}

/// Grava os pagamentos num lançamento, com a nota dele. O que é pago com crédito sai do mais antigo.
fn inserir_pagamentos(
    con: &Connection, ctx: &Ctx, prestador: &str, mes: &Mes, lista: &[NovoPagamento],
) -> Res<Vec<i64>> {
    let total: i64 = lista.iter().map(|p| p.valor).sum();
    if total > mes.saldo {
        return Err(Erro::valor(format!(
            "O total informado ({}) passa do saldo do lançamento ({}).",
            reais(total),
            reais(mes.saldo)
        )));
    }
    let mut ids = Vec::with_capacity(lista.len());
    let mut inserir = |p: &NovoPagamento, valor: i64, credito: i64| -> Res<()> {
        con.execute(
            "INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, id_transacao,
                 observacao, nota_chave, nota_numero, criado_em, criado_por, credito)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                mes.id, prestador, p.data, p.forma, valor, p.id_transacao, p.observacao,
                mes.nota_chave, mes.nota_numero, ctx.agora, ctx.quem, credito
            ],
        )?;
        ids.push(con.last_insert_rowid());
        Ok(())
    };
    for p in lista {
        if p.forma != CREDITO {
            inserir(p, p.valor, 0)?;
            continue;
        }
        // Sai do crédito mais antigo, e do seguinte o que faltar.
        let conta = conta_em(con, prestador, mes.conta)?;
        let cliente = Cliente { documento: &conta.tomador, nome: &conta.tomador_nome };
        let ambiente = ambiente_do_credito(&mes.ambiente);
        conferir_credito(con, prestador, &cliente, ambiente, p.valor)?;
        let mut falta = p.valor;
        for c in creditos_do_cliente(con, prestador, &cliente, ambiente)? {
            let parte = falta.min(c.disponivel);
            if parte > 0 {
                inserir(p, parte, c.id)?;
                falta -= parte;
                let detalhe = format!("{} em {}", reais(parte), mes.registro());
                anotar(con, ctx, prestador, c.guarda, &c.nome, "Crédito utilizado", &detalhe)?;
            }
        }
    }
    Ok(ids)
}


/// "R$ 200,00 (Pix, 10/12/2026) do vencimento 10/01/2027; continuam agendados R$ 300,00".
fn texto_da_baixa(p: &NovoPagamento, vencimento: &str, saldo: i64) -> String {
    let resto = if saldo > 0 { format!("continuam agendados {}", reais(saldo)) } else { "quitado".into() };
    format!("{} do vencimento {}; {resto}", p.texto(), dia_br(vencimento))
}

pub(crate) fn estornar_pagamento_em(
    con: &Connection, ctx: &Ctx, prestador: &str, id: i64, motivo_: &str,
) -> Res<Value> {
    let motivo = motivo(motivo_, "do estorno")?;
    let pagamento = con
        .query_row(
            &format!("{SQL_PAGAMENTO} WHERE prestador = ?1 AND id = ?2"),
            params![prestador, id],
            pagamento_da_linha,
        )
        .optional()?;
    let Some(pagamento) = pagamento else {
        return Err(Erro::valor("Pagamento não encontrado."));
    };
    let Pagamento { estornado, mes, valor, .. } = pagamento;
    if estornado {
        return Err(Erro::valor("Este pagamento já foi estornado."));
    }
    let lancamento = mes_em(con, ctx, prestador, mes)?;
    fora_das_pendencias(&lancamento)?;
    fora_do_credito(&lancamento)?;
    estornar(con, ctx, prestador, id, &motivo)?;
    let detalhe = format!("{}. Motivo: {motivo}", pagamento.texto());
    anotar(con, ctx, prestador, lancamento.conta, &lancamento.registro(), "Pagamento estornado", &detalhe)?;
    registro::info(
        LOG,
        &format!(
            "Pagamento {id} estornado no lançamento {mes}: {} (prestador={}).",
            reais(valor), mascarar(prestador)
        ),
    );
    Ok(json!({ "id": id, "mes": mes }))
}

fn estornar(con: &Connection, ctx: &Ctx, prestador: &str, id: i64, motivo: &str) -> Res<()> {
    con.execute(
        "UPDATE receber_pagamento SET estornado = 1, estornado_em = ?3, estornado_por = ?4,
                motivo_estorno = ?5
         WHERE prestador = ?1 AND id = ?2",
        params![prestador, id, ctx.agora, ctx.quem, motivo],
    )?;
    Ok(())
}

// --------------------------------------------------------------------------------------------- //
// A nota e a conta do serviço (Emitir › Vincular pagamento)
// --------------------------------------------------------------------------------------------- //

/// Um recebimento combinado para depois: vira um lançamento em aberto da conta.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NovoAgendamento {
    pub valor: i64,
    pub vencimento: String,
    pub observacao: String,
}

/// Lista de agendamentos da tela: `[{valor (centavos), vencimento, observacao?}]`.
fn ler_agendamentos(v: &Value) -> Res<Vec<NovoAgendamento>> {
    let lista = match v {
        Value::Null => return Ok(Vec::new()),
        Value::Array(l) => l,
        _ => return Err(Erro::valor("Lista de agendamentos inválida.")),
    };
    if lista.len() > MAX_PAGAMENTOS {
        return Err(Erro::valor(format!("No máximo {MAX_PAGAMENTOS} agendamentos por nota.")));
    }
    lista
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let rotulo = format!("Agendamento nº {}", i + 1);
            let dia = data(
                a.get("vencimento").and_then(Value::as_str).unwrap_or(""),
                &format!("{rotulo}: data de vencimento"),
            )?;
            Ok(NovoAgendamento {
                valor: centavos(a.get("valor").unwrap_or(&Value::Null), &rotulo)?,
                vencimento: dia.format("%Y-%m-%d").to_string(),
                observacao: campo(a, "observacao", MAX_OBSERVACAO, &format!("{rotulo}: observações"), true)?,
            })
        })
        .collect()
}

/// O que a janela pergunta ao abrir: de quem é a nota e de que serviço.
pub(crate) struct PerguntaDaNota {
    pub tomador: String,
    pub tomador_nome: String,
    pub servico: Servico,
    pub teste: bool,
}

impl PerguntaDaNota {
    fn ler(a: &Value) -> Res<Self> {
        Ok(PerguntaDaNota {
            tomador: so_doc(texto_ou(a, "tomador", "")),
            tomador_nome: campo(a, "tomador_nome", MAX_NOME, "Cliente", false)?,
            servico: Servico {
                codigo: campo(a, "servico", 100, "Serviço", false)?,
                nome: nome_de_conta(a, "servico_nome", "Serviço")?,
            },
            teste: logico(a, "homologacao"),
        })
    }
}

/// A conta do serviço da nota (ou o nome com que ela vai nascer) e quanto o cliente tem de crédito, em
/// todas as contas dele. O recebido e o agendado são só da nota: nada do que está na conta entra nela.
pub(crate) fn conta_da_nota(con: &Connection, prestador: &str, p: &PerguntaDaNota) -> Res<Value> {
    let cliente = Cliente { documento: &p.tomador, nome: &p.tomador_nome };
    let conta = match conta_do_servico(con, prestador, &cliente, &p.servico)? {
        ContaDoServico::Existente(c) => json!({ "id": c.id, "nome": c.nome }),
        ContaDoServico::Nova(nome) => json!({ "id": null, "nome": nome }),
    };
    let credito = credito_disponivel(con, prestador, &cliente, ambiente_da_nota(p.teste))?;
    Ok(json!({ "conta": conta, "credito": credito }))
}

/// Os pagamentos que valem num lançamento.
fn recebimentos(con: &Connection, mes: i64) -> Res<Vec<Pagamento>> {
    Ok(con
        .prepare_cached(&format!("{SQL_PAGAMENTO} WHERE conta = ?1 AND estornado = 0 ORDER BY data, id"))?
        .query_map([mes], pagamento_da_linha)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// O que a tela Emitir manda em `pagamentos` junto com a emissão. Fica guardado (`receber_vinculo`)
/// enquanto a nota é enviada.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PedidoEmissao {
    pub servico_nome: String,
    pub pagamentos: Vec<NovoPagamento>,
    pub agendamentos: Vec<NovoAgendamento>,
    /// O valor a receber que a janela fechou, em centavos.
    pub valor: i64,
    pub tomador_nome: String,
    /// AAAA-MM
    pub competencia: String,
}

impl PedidoEmissao {
    fn total(&self) -> i64 {
        self.pagamentos.iter().map(|p| p.valor).sum::<i64>()
            + self.agendamentos.iter().map(|a| a.valor).sum::<i64>()
    }

    /// Quanto da nota sai do crédito de cliente.
    fn do_credito(&self) -> i64 {
        self.pagamentos.iter().filter(|p| p.forma == CREDITO).map(|p| p.valor).sum()
    }
}

/// Lê e confere o formato (antes de emitir). `None` quando não há vínculo.
pub fn ler_pedido(v: Option<&Value>) -> Res<Option<PedidoEmissao>> {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let hoje = chrono::Local::now().date_naive();
    Ok(Some(PedidoEmissao {
        servico_nome: nome_de_conta(v, "servico_nome", "Serviço")?,
        pagamentos: ler_pagamentos(v.get("pagamentos").unwrap_or(&Value::Null), hoje)?,
        agendamentos: ler_agendamentos(v.get("agendamentos").unwrap_or(&Value::Null))?,
        valor: centavos(v.get("valor").unwrap_or(&Value::Null), "Valor da nota")?,
        tomador_nome: campo(v, "tomador_nome", MAX_NOME, "Cliente", false)?,
        competencia: campo(v, "competencia", 7, "Competência", false)?,
    }))
}

/// Antes de emitir: o crédito ainda está disponível, e a soma do recebido com o agendado fecha com o valor
/// da nota.
fn conferir_pedido_em(
    con: &Connection, prestador: &str, tomador: &str, teste: bool, pedido: &PedidoEmissao,
) -> Res<()> {
    let cliente = Cliente { documento: tomador, nome: &pedido.tomador_nome };
    conferir_credito(con, prestador, &cliente, ambiente_da_nota(teste), pedido.do_credito())?;
    nao_fecha(pedido.total(), pedido.valor)
}

/// O recebido com o agendado tem de somar o valor da nota.
fn nao_fecha(total: i64, valor: i64) -> Res<()> {
    if total == valor {
        return Ok(());
    }
    Err(Erro::valor(format!(
        "O recebido com o agendado ({}) não fecha com o valor da nota ({}). Abra a janela e confira de novo.",
        reais(total), reais(valor)
    )))
}

/// O que importa da NFS-e autorizada (lida do Cofre).
#[derive(Debug, Clone)]
pub(crate) struct NotaResumo {
    pub chave: String,
    pub numero: String,
    pub teste: bool,
    /// Valor a receber.
    pub valor: i64,
    pub tomador_nome: String,
    pub competencia: String,
}

impl NotaResumo {
    fn da_nota(n: &cofre::Nota) -> Res<Self> {
        if n.papel != "E" {
            return Err(Erro::valor("Só notas emitidas pelo prestador entram em Pagamentos."));
        }
        // Cancelada ou substituída antes de os pagamentos entrarem: entram do mesmo jeito, e o
        // [acertar] cuida deles.
        let valor = centavos_de(cofre::valor_a_receber(n)?);
        if valor <= 0 {
            return Err(Erro::valor("Esta NFS-e não tem valor a receber."));
        }
        Ok(NotaResumo {
            chave: n.chave.clone(),
            numero: n.nNFSe.clone(),
            teste: n.amb != "1",
            valor,
            tomador_nome: n.toma_nome.clone(),
            competencia: n.dCompet.chars().take(7).collect(),
        })
    }

    fn do_cofre(prestador: &str, chave: &str) -> Res<Self> {
        let nota = cofre::nota_por_chave(prestador, chave)?
            .ok_or_else(|| Erro::valor("A NFS-e emitida não foi encontrada no Cofre."))?;
        Self::da_nota(&nota)
    }

    /// A DPS em contingência: ainda sem NFS-e, com o que a janela informou.
    fn na_fila(protocolo: &str, dps: &str, teste: bool, p: &PedidoEmissao) -> Self {
        NotaResumo {
            chave: format!("{NA_FILA}{protocolo}"),
            numero: numero_da_dps(dps),
            teste,
            valor: p.valor,
            tomador_nome: p.tomador_nome.clone(),
            competencia: p.competencia.clone(),
        }
    }

    fn em_fila(&self) -> bool {
        self.chave.starts_with(NA_FILA)
    }

    /// "NFS-e nº 118 (homologação)" ou "DPS nº 101 em contingência (produção)".
    fn rotulo(&self) -> String {
        let ambiente = if self.teste { "homologação" } else { "produção" };
        if self.em_fila() {
            format!("DPS nº {} em contingência ({ambiente})", self.numero)
        } else {
            format!("NFS-e nº {} ({ambiente})", self.numero)
        }
    }
}

/// A chave provisória dos lançamentos de uma nota em contingência: isto e o protocolo da emissão. O
/// número deles é o da DPS.
const NA_FILA: &str = "fila:";

/// "2_900_000000101" (ou com a marca de número devolvido, "~…") -> "101".
fn numero_da_dps(dps: &str) -> String {
    let n = dps.split('~').next().unwrap_or("").rsplit('_').next().unwrap_or("").trim_start_matches('0');
    n.to_string()
}

/// Como está a emissão que usou este protocolo.
struct Emissao {
    dps: String,
    /// fila | emitida | rejeitada | cancelada | cancelada_conferir
    situacao: String,
    /// A chave da NFS-e, depois de emitida.
    chave: String,
}

fn emissao_do_protocolo(con: &Connection, prestador: &str, protocolo: &str) -> Res<Option<Emissao>> {
    Ok(con
        .query_row(
            "SELECT dps, situacao, CASE WHEN json_valid(resultado)
                    THEN COALESCE(resultado ->> '$.official_nfse.chaveAcesso', '') ELSE '' END
             FROM emissao_operacao WHERE prestador = ?1 AND protocolo = ?2",
            [prestador, protocolo],
            |r| Ok(Emissao { dps: r.get(0)?, situacao: r.get(1)?, chave: r.get(2)? }),
        )
        .optional()?)
}

/// Os protocolos das emissões que este processo está fazendo agora. O vínculo delas não é resto de uma
/// queda: [acertar] não mexe.
static EM_CURSO: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn em_curso() -> std::sync::MutexGuard<'static, Vec<String>> {
    EM_CURSO.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// O vínculo de uma emissão, do pedido da tela até a resposta da SEFIN. Guardado antes do envio, ele
/// sobrevive a uma queda no meio: a próxima passada de [acertar] termina o que faltou.
pub struct VinculoDaEmissao {
    prestador: String,
    protocolo: String,
}

impl VinculoDaEmissao {
    /// Confere o pedido e o guarda, numa transação só: daqui até a resposta da SEFIN, o crédito que ele usa
    /// está reservado, e outra emissão (ou baixa) não conta com ele.
    pub fn reservar(
        prestador: &str, tomador: &str, servico: &str, ambiente: &str, protocolo: &str,
        pedido: &PedidoEmissao,
    ) -> Res<Self> {
        crate::permissoes::exigir("emitir.vincular_pagamento")?;
        let v = VinculoDaEmissao { prestador: so_doc(prestador), protocolo: protocolo.to_ascii_lowercase() };
        em_curso().push(v.protocolo.clone());
        // Recusado, `v` sai da lista ao ser descartado.
        em_transacao(|con| reservar_em(con, &Ctx::agora(), &v, &so_doc(tomador), servico, ambiente, pedido))?;
        registro::info(
            LOG,
            &format!(
                "Pagamentos reservados para a nota em emissão: {} no total, {} do crédito de cliente, cliente={} (prestador={}).",
                reais(pedido.total()), reais(pedido.do_credito()), mascarar(tomador), mascarar(&v.prestador)
            ),
        );
        Ok(v)
    }

    /// Depois do envio, com ou sem sucesso: grava os pagamentos na nota emitida ou na DPS em
    /// contingência; recusada, descarta o vínculo (a tela continua com ele). `Null` = nada gravado.
    pub fn concluir(self) -> Res<Value> {
        gravar_vinculo(&Ctx::agora(), &self.prestador, &self.protocolo)
    }
}

impl Drop for VinculoDaEmissao {
    fn drop(&mut self) {
        // Só uma vez: o mesmo pedido, repetido depois de uma queda, pode estar esperando este terminar.
        let mut lista = em_curso();
        if let Some(i) = lista.iter().position(|p| *p == self.protocolo) {
            lista.swap_remove(i);
        }
    }
}

fn reservar_em(
    con: &Connection, ctx: &Ctx, v: &VinculoDaEmissao, tomador: &str, servico: &str, ambiente: &str,
    pedido: &PedidoEmissao,
) -> Res<()> {
    // O pedido repetido troca a própria reserva.
    con.execute(
        "DELETE FROM receber_vinculo WHERE prestador = ?1 AND protocolo = ?2",
        [&v.prestador, &v.protocolo],
    )?;
    // O que já foi enviado com este protocolo não se confere de novo: a emissão devolve o resultado que tem,
    // e os pagamentos já estão na nota.
    if emissao_do_protocolo(con, &v.prestador, &v.protocolo)?.is_none() {
        conferir_pedido_em(con, &v.prestador, tomador, ambiente != "1", pedido)
            .map_err(|e| Erro::valor(format!("Vincular pagamento: {}", e.msg)))?;
    }
    con.execute(
        "INSERT INTO receber_vinculo (prestador, protocolo, tomador, servico, ambiente, pedido, criado_em)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            v.prestador, v.protocolo, tomador, servico, ambiente, serde_json::to_string(pedido)?, ctx.agora
        ],
    )?;
    Ok(())
}

/// O vínculo guardado, já com a resposta da emissão. Idempotente: repetir não grava de novo.
fn gravar_vinculo(ctx: &Ctx, prestador: &str, protocolo: &str) -> Res<Value> {
    let (tomador, servico, ambiente, pedido, emissao) = {
        let con = banco::conn()?;
        let guardado: Option<(String, String, String, String)> = con
            .query_row(
                "SELECT tomador, servico, ambiente, pedido FROM receber_vinculo
                 WHERE prestador = ?1 AND protocolo = ?2",
                [prestador, protocolo],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((tomador, servico, ambiente, pedido)) = guardado else { return Ok(Value::Null) };
        let pedido: PedidoEmissao = serde_json::from_str(&pedido)?;
        (tomador, servico, ambiente, pedido, emissao_do_protocolo(&con, prestador, protocolo)?)
    };
    let nota = match emissao {
        None => None,
        Some(e) if e.situacao == "rejeitada" => None,
        Some(e) if e.situacao == "emitida" => Some(NotaResumo::do_cofre(prestador, &e.chave)?),
        Some(e) => Some(NotaResumo::na_fila(protocolo, &e.dps, ambiente != "1", &pedido)),
    };
    let r = em_transacao(|con| {
        // A reserva sai antes: os pagamentos da nota usam o crédito que era dela.
        con.execute(
            "DELETE FROM receber_vinculo WHERE prestador = ?1 AND protocolo = ?2",
            [prestador, protocolo],
        )?;
        match &nota {
            Some(n) => registrar_nota_em(con, ctx, prestador, &tomador, &servico, n, &pedido),
            None => Ok(Value::Null),
        }
    })?;
    let valor = |campo: &str| reais(r[campo].as_i64().unwrap_or(0));
    registro::info(
        LOG,
        &match &nota {
            None => format!(
                "Pagamentos não vinculados: a nota não foi emitida (prestador={}).",
                mascarar(prestador)
            ),
            Some(n) => format!(
                "Pagamentos da {} registrados na conta {}: recebido={}, agendado={}, ajuste={} (prestador={}).",
                n.rotulo(), r["conta"], valor("recebido"), valor("agendado"), valor("ajuste"),
                mascarar(prestador)
            ),
        },
    );
    Ok(r)
}

/// Uma linha nova da nota na conta: o que já foi recebido (`vencimento`: o dia do último pagamento) ou um
/// agendamento.
fn lancar_da_nota(
    con: &Connection, ctx: &Ctx, prestador: &str, conta: i64, nota: &NotaResumo, linha: &NovoAgendamento,
) -> Res<i64> {
    let referencia = if nota.competencia.is_empty() {
        ctx.hoje.format("%Y-%m").to_string()
    } else {
        nota.competencia.clone()
    };
    con.execute(
        "INSERT INTO receber_conta (prestador, grupo, descricao, referencia, valor, vencimento,
             origem, nota_chave, nota_numero, observacao, ambiente, criado_em, criado_por)
         VALUES (?1, ?2, '', ?3, ?4, ?5, 'emissao', ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            prestador, conta, referencia, linha.valor, linha.vencimento, nota.chave, nota.numero,
            linha.observacao, ambiente_da_nota(nota.teste), ctx.agora, ctx.quem
        ],
    )?;
    Ok(con.last_insert_rowid())
}

/// A linha do que já foi recebido.
fn linha_dos_recebidos(lista: &[NovoPagamento]) -> NovoAgendamento {
    NovoAgendamento {
        valor: lista.iter().map(|p| p.valor).sum(),
        vencimento: lista.iter().map(|p| p.data.clone()).max().unwrap_or_default(),
        observacao: String::new(),
    }
}

/// Mais uma linha no registro de que `parte` faz parte: a da mesma nota ou do mesmo lançamento feito à mão,
/// cuja referência é o mês do vencimento.
fn lancar_no_registro(
    con: &Connection, ctx: &Ctx, prestador: &str, parte: &Mes, linha: &NovoAgendamento,
) -> Res<i64> {
    con.execute(
        "INSERT INTO receber_conta (prestador, grupo, tipo, descricao, referencia, valor, vencimento, origem,
             serie, parcela, parcelas, nota_chave, nota_numero, observacao, ambiente, criado_em, criado_por,
             registro)
         SELECT prestador, grupo, tipo, descricao,
             CASE nota_chave WHEN '' THEN substr(?4, 1, 7) ELSE referencia END, ?3, ?4, origem,
             serie, parcela, parcelas, nota_chave, nota_numero, ?5, ambiente, ?6, ?7,
             CASE nota_chave WHEN '' THEN ?8 ELSE 0 END
         FROM receber_conta WHERE prestador = ?1 AND id = ?2",
        params![
            prestador, parte.id, linha.valor, linha.vencimento, linha.observacao, ctx.agora, ctx.quem,
            parte.registro_id
        ],
    )?;
    Ok(con.last_insert_rowid())
}

/// "R$ 300,00 para 10/01/2027 (2ª parcela)".
fn texto_do_agendamento(a: &NovoAgendamento) -> String {
    let observacao = if a.observacao.is_empty() { String::new() } else { format!(" ({})", a.observacao) };
    format!("{} para {}{observacao}", reais(a.valor), dia_br(&a.vencimento))
}

/// Os agendamentos com a soma igual a `falta`, o que a nota autorizada deixou por receber. O valor a
/// receber é estimado antes de emitir (o ISSQN retido, o IBS e a CBS saem da SEFIN): a diferença fica
/// no último agendamento, que some se zerar; sem nenhum, o que faltou vence hoje.
fn ajustar_agendamentos(
    lista: &[NovoAgendamento], falta: i64, hoje: NaiveDate,
) -> Vec<NovoAgendamento> {
    let mut lista = lista.to_vec();
    let mut diferenca = falta.max(0) - lista.iter().map(|a| a.valor).sum::<i64>();
    if diferenca > 0 {
        match lista.last_mut() {
            Some(ultimo) => ultimo.valor += diferenca,
            None => lista.push(NovoAgendamento {
                valor: diferenca,
                vencimento: hoje.format("%Y-%m-%d").to_string(),
                observacao: String::new(),
            }),
        }
    }
    while diferenca < 0 {
        let Some(ultimo) = lista.last_mut() else { break };
        let tira = ultimo.valor.min(-diferenca);
        ultimo.valor -= tira;
        diferenca += tira;
        if ultimo.valor == 0 {
            lista.pop();
        }
    }
    lista
}

pub(crate) fn registrar_nota_em(
    con: &Connection, ctx: &Ctx, prestador: &str, tomador: &str, servico: &str, nota: &NotaResumo,
    pedido: &PedidoEmissao,
) -> Res<Value> {
    let ja: Option<(i64, String)> = con
        .query_row(
            "SELECT g.id, g.nome FROM receber_conta c JOIN receber_grupo g ON g.id = c.grupo
             WHERE c.prestador = ?1 AND (c.nota_chave = ?2 OR EXISTS (
                 SELECT 1 FROM receber_pagamento p WHERE p.conta = c.id AND p.nota_chave = ?2))
             LIMIT 1",
            params![prestador, nota.chave],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((conta, nome)) = ja {
        return Ok(json!({ "conta": conta, "nome": nome, "ja_registrado": true }));
    }
    let documento = so_doc(tomador);
    let cliente = Cliente { documento: &documento, nome: &nota.tomador_nome };
    let servico = Servico { codigo: servico.into(), nome: pedido.servico_nome.clone() };
    let conta = abrir_conta_do_servico(con, ctx, prestador, &cliente, &servico)?;
    // O crédito fica reservado durante a emissão. Se mesmo assim faltar (excluído em produção com a nota em
    // homologação, por exemplo), a nota não espera: o que faltou fica a receber.
    let mut credito = credito_disponivel(con, prestador, &cliente, ambiente_da_nota(nota.teste))?;
    let mut pagamentos = pedido.pagamentos.clone();
    for p in pagamentos.iter_mut().filter(|p| p.forma == CREDITO) {
        if p.valor > credito {
            registro::aviso(
                LOG,
                &format!(
                    "{}: o crédito de cliente foi usado durante a emissão; faltaram {} (prestador={}).",
                    nota.rotulo(), reais(p.valor - credito), mascarar(prestador)
                ),
            );
            p.valor = credito;
        }
        credito -= p.valor;
    }
    pagamentos.retain(|p| p.valor > 0);
    let recebido: i64 = pagamentos.iter().map(|p| p.valor).sum();
    let agendamentos = ajustar_agendamentos(&pedido.agendamentos, nota.valor - recebido, ctx.hoje);
    let agendado: i64 = agendamentos.iter().map(|a| a.valor).sum();
    let mut ids = Vec::with_capacity(agendamentos.len() + 1);
    if recebido > 0 {
        let id = lancar_da_nota(con, ctx, prestador, conta, nota, &linha_dos_recebidos(&pagamentos))?;
        inserir_pagamentos(con, ctx, prestador, &mes_em(con, ctx, prestador, id)?, &pagamentos)?;
        ids.push(id);
    }
    for a in &agendamentos {
        ids.push(lancar_da_nota(con, ctx, prestador, conta, nota, a)?);
    }
    if let Some(id) = ids.first() {
        let registro = mes_em(con, ctx, prestador, *id)?.registro();
        let anotar = |acao: &str, detalhe: &str| anotar(con, ctx, prestador, conta, &registro, acao, detalhe);
        anotar(
            "Nota vinculada",
            &format!("{}: {} recebidos e {} agendados", reais(nota.valor), reais(recebido), reais(agendado)),
        )?;
        pagamentos.iter().try_for_each(|p| anotar("Pagamento recebido", &p.texto()))?;
        agendamentos.iter().try_for_each(|a| anotar("Agendamento incluído", &texto_do_agendamento(a)))?;
    }
    Ok(json!({
        "conta": conta,
        "nome": conta_em(con, prestador, conta)?.nome,
        "lancamentos": ids,
        "recebido": recebido,
        "agendado": agendado,
        // O quanto a nota saiu diferente do valor que a janela fechou.
        "ajuste": nota.valor - pedido.valor,
    }))
}

// --------------------------------------------------------------------------------------------- //
// Gerenciar os pagamentos de um registro
// --------------------------------------------------------------------------------------------- //

const MUDOU: &str =
    "Os pagamentos mudaram depois que a janela abriu. Feche e abra Gerenciar pagamentos de novo.";

/// O registro que a janela Gerenciar pagamentos mostra.
enum Registro<'a> {
    Nota(&'a str),
    /// Um lançamento feito à mão ([Mes::registro_id]).
    Lancamento(i64),
}

impl<'a> Registro<'a> {
    fn ler(r: &'a Value) -> Res<Self> {
        match (r.get("lancamento").and_then(Value::as_i64), texto_ou(r, "nota", "")) {
            (Some(id), _) => Ok(Registro::Lancamento(id)),
            (None, "") => Err(Erro::valor(MUDOU)),
            (None, nota) => Ok(Registro::Nota(nota)),
        }
    }

    /// As partes que valem, do vencimento mais antigo para o mais novo.
    fn meses(&self, con: &Connection, ctx: &Ctx, prestador: &str) -> Res<Vec<Mes>> {
        match self {
            Registro::Nota(chave) => meses_da_nota(con, ctx, prestador, chave),
            Registro::Lancamento(id) => {
                let mut meses = meses_do_lancamento(con, ctx, prestador, *id)?;
                meses.retain(|m| !m.cancelada);
                Ok(meses)
            }
        }
    }
}

/// Os ids de uma lista da tela: `[1, 2]` ou, com `campo`, `[{id: 1}, {}]` (sem id = novo, `None`).
fn ids_da_tela(v: &Value, campo_: Option<&str>) -> Vec<Option<i64>> {
    let id = |i: &Value| campo_.map_or(Some(i), |c| i.get(c)).and_then(Value::as_i64);
    v.as_array().into_iter().flatten().map(id).collect()
}

/// Grava de uma vez o que a janela Gerenciar pagamentos mostra de um registro: os pagamentos recebidos e o
/// que está agendado. Numa nota, a soma continua a ser o valor dela. No lançamento feito à mão, ela é o
/// valor dele: muda com o que a pessoa incluir ou excluir, mas não fica sem nada.
///
/// `{nota | lancamento, versao, recebidos: [{id?, baixa_de?, data, forma, valor, id_transacao}],
///   excluidos: [id], agendados: [{id?, valor, vencimento, observacao}], desagendados: [id]}`
///
/// `versao` é o maior `alterado_em` dos lançamentos que a janela leu.
/// O `id` de um recebido é o do pagamento; o de um agendado, o do lançamento, e `valor` é o que ainda
/// falta receber dele. `baixa_de` diz de qual agendado o recebimento é: o resto dele, se houver, continua
/// agendado. Tudo o que está gravado tem de aparecer, para nada mudar sem a pessoa ver.
pub(crate) fn salvar_registro_em(con: &Connection, ctx: &Ctx, prestador: &str, r: &Value) -> Res<Value> {
    let nulo = Value::Null;
    let alvo = Registro::ler(r)?;
    let meses = alvo.meses(con, ctx, prestador)?;
    let Some(primeiro) = meses.first() else { return Err(Erro::valor(MUDOU)) };
    meses.iter().try_for_each(|m| fora_das_pendencias(m).and_then(|()| fora_do_credito(m)))?;
    let (conta, registro) = (primeiro.conta, primeiro.registro());
    let gravados =
        meses.iter().map(|m| recebimentos(con, m.id)).collect::<Res<Vec<_>>>()?.concat();

    let lista = r.get("recebidos").unwrap_or(&nulo);
    let recebidos = ler_pagamentos(lista, ctx.hoje)?;
    let (ids, baixas) = (ids_da_tela(lista, Some("id")), ids_da_tela(lista, Some("baixa_de")));
    let excluidos = ids_da_tela(r.get("excluidos").unwrap_or(&nulo), None);
    let lista = r.get("agendados").unwrap_or(&nulo);
    let agendados = ler_agendamentos(lista)?;
    let ids_agendados = ids_da_tela(lista, Some("id"));
    let desagendados = ids_da_tela(r.get("desagendados").unwrap_or(&nulo), None);
    let mesmos = |tela: [&[Option<i64>]; 2], mut gravados: Vec<i64>| {
        let mut tela: Vec<i64> = tela.concat().into_iter().flatten().collect();
        tela.sort_unstable();
        gravados.sort_unstable();
        tela == gravados
    };
    let abertos: Vec<i64> = meses.iter().filter(|m| m.saldo > 0).map(|m| m.id).collect();
    if meses.iter().map(|m| m.alterado_em.as_str()).max() != Some(texto_ou(r, "versao", ""))
        || !mesmos([&ids, &excluidos], gravados.iter().map(|p| p.id).collect())
        || !baixas.iter().flatten().all(|b| abertos.contains(b))
        || !mesmos([&ids_agendados, &desagendados], abertos)
    {
        return Err(Erro::valor(MUDOU));
    }
    let antes: i64 = meses.iter().map(|m| m.valor).sum();
    let valor = recebidos.iter().map(|p| p.valor).sum::<i64>() + agendados.iter().map(|a| a.valor).sum::<i64>();
    if primeiro.tem_nota() {
        nao_fecha(valor, antes)?;
    } else if valor == 0 {
        return Err(Erro::valor(
            "Inclua um pagamento ou um agendamento. Para tirar o lançamento da conta, use Excluir lançamento.",
        ));
    }
    let mut feito = 0;
    let mut anotar = |acao: &str, detalhe: &str| {
        feito += 1;
        anotar(con, ctx, prestador, conta, &registro, acao, detalhe)
    };

    // 1. O que já estava recebido: sai, muda no lugar ou, se envolve crédito, sai e entra de novo.
    let mut recebido_em: HashMap<i64, i64> = meses.iter().map(|m| (m.id, m.recebido)).collect();
    let mut entram: Vec<(Option<i64>, &NovoPagamento)> = Vec::new();
    for velho in &gravados {
        let recebido = recebido_em.entry(velho.mes).or_default();
        let Some(novo) = ids.iter().position(|i| *i == Some(velho.id)).map(|i| &recebidos[i]) else {
            estornar(con, ctx, prestador, velho.id, "Excluído em Gerenciar pagamentos")?;
            *recebido -= velho.valor;
            anotar("Pagamento excluído", &velho.texto())?;
            continue;
        };
        let mudou = diferencas(&[
            ("forma", nome_da_forma(&velho.forma).into(), nome_da_forma(&novo.forma).into()),
            ("valor", reais(velho.valor), reais(novo.valor)),
            ("data", dia_br(&velho.data), dia_br(&novo.data)),
            ("identificador", velho.id_transacao.clone(), novo.id_transacao.clone()),
        ]);
        if mudou.is_empty() {
            continue;
        }
        if (velho.forma == CREDITO || novo.forma == CREDITO)
            && (velho.forma != novo.forma || velho.valor != novo.valor)
        {
            con.execute("DELETE FROM receber_pagamento WHERE prestador = ?1 AND id = ?2", params![prestador, velho.id])?;
            *recebido -= velho.valor;
            entram.push((Some(velho.mes), novo));
        } else {
            con.execute(
                "UPDATE receber_pagamento SET data = ?3, forma = ?4, valor = ?5, id_transacao = ?6
                 WHERE prestador = ?1 AND id = ?2",
                params![prestador, velho.id, novo.data, novo.forma, novo.valor, novo.id_transacao],
            )?;
            *recebido += novo.valor - velho.valor;
        }
        anotar("Pagamento alterado", &format!("{}: {mudou}", velho.texto()))?;
    }

    // 2. O que entra agora: uma baixa de um agendado ou um recebimento à parte.
    let mut a_parte: Vec<NovoPagamento> = Vec::new();
    for ((novo, id), baixa_de) in recebidos.iter().zip(&ids).zip(&baixas) {
        if id.is_none() {
            match baixa_de {
                Some(_) => entram.push((*baixa_de, novo)),
                None => {
                    anotar("Pagamento recebido", &novo.texto())?;
                    a_parte.push(novo.clone());
                }
            }
        }
    }

    // 3. O valor de cada lançamento: o que ele tem recebido mais o que continua agendado nele.
    let mut vazios = Vec::new();
    for m in &meses {
        let entra: i64 = entram.iter().filter(|(mes, _)| *mes == Some(m.id)).map(|(_, p)| p.valor).sum();
        let agendado = ids_agendados.iter().position(|i| *i == Some(m.id)).map(|i| &agendados[i]);
        // O que continuaria agendado só com as baixas desta edição.
        let mut resto = m.saldo;
        for ((novo, id), _) in recebidos.iter().zip(&ids).zip(&baixas).filter(|(_, b)| **b == Some(m.id)) {
            if id.is_none() {
                resto = (resto - novo.valor).max(0);
                anotar("Baixa", &texto_da_baixa(novo, &m.vencimento, resto))?;
            }
        }
        match agendado {
            Some(a) => {
                let mudou = diferencas(&[
                    ("valor", reais(resto), reais(a.valor)),
                    ("vencimento", dia_br(&m.vencimento), dia_br(&a.vencimento)),
                    ("observações", m.observacao.clone(), a.observacao.clone()),
                ]);
                if !mudou.is_empty() {
                    let era = format!("{} para {}", reais(resto), dia_br(&m.vencimento));
                    anotar("Agendamento alterado", &format!("{era}: {mudou}"))?;
                }
            }
            None if resto > 0 => {
                anotar("Agendamento excluído", &format!("{} para {}", reais(resto), dia_br(&m.vencimento)))?;
            }
            None => {}
        }
        let valor = recebido_em[&m.id] + entra + agendado.map_or(0, |a| a.valor);
        if valor == 0 {
            vazios.push(m.id);
            continue;
        }
        let (vencimento, observacao) =
            agendado.map_or((&m.vencimento, &m.observacao), |a| (&a.vencimento, &a.observacao));
        con.execute(
            "UPDATE receber_conta SET valor = ?3, vencimento = ?4, observacao = ?5, alterado_em = ?6,
                    referencia = CASE nota_chave WHEN '' THEN substr(?4, 1, 7) ELSE referencia END
             WHERE prestador = ?1 AND id = ?2",
            params![prestador, m.id, valor, vencimento, observacao, ctx.agora],
        )?;
    }

    // 4. Os pagamentos e os agendamentos novos, e por fim os lançamentos que ficaram sem nada.
    for (mes, p) in &entram {
        let mes = mes_em(con, ctx, prestador, mes.unwrap_or_default())?;
        inserir_pagamentos(con, ctx, prestador, &mes, std::slice::from_ref(*p))?;
    }
    if !a_parte.is_empty() {
        let id = lancar_no_registro(con, ctx, prestador, primeiro, &linha_dos_recebidos(&a_parte))?;
        inserir_pagamentos(con, ctx, prestador, &mes_em(con, ctx, prestador, id)?, &a_parte)?;
    }
    for (a, id) in agendados.iter().zip(&ids_agendados) {
        if id.is_none() {
            lancar_no_registro(con, ctx, prestador, primeiro, a)?;
            anotar("Agendamento incluído", &texto_do_agendamento(a))?;
        }
    }
    if !vazios.is_empty() {
        // Os pagamentos estornados da parte que sai continuam no registro.
        let fica = alvo.meses(con, ctx, prestador)?.into_iter().find(|m| !vazios.contains(&m.id));
        let Some(fica) = fica else { return Err(Erro::valor(MUDOU)) };
        for id in &vazios {
            con.execute(
                "UPDATE receber_pagamento SET conta = ?3 WHERE prestador = ?1 AND conta = ?2",
                params![prestador, id, fica.id],
            )?;
            con.execute("DELETE FROM receber_conta WHERE prestador = ?1 AND id = ?2", params![prestador, id])?;
        }
    }
    registro::info(
        LOG,
        &format!(
            "Pagamentos {} salvos: {feito} mudança(s), {} recebido(s), {} agendado(s), valor={} (prestador={}).",
            match alvo {
                Registro::Nota(_) => format!("da {registro}"),
                Registro::Lancamento(id) => format!("do lançamento {id}"),
            },
            recebidos.len(), agendados.len(), reais(valor), mascarar(prestador)
        ),
    );
    Ok(json!({ "conta": conta, "mudancas": feito }))
}

// --------------------------------------------------------------------------------------------- //
// Pendências: a nota que perdeu o efeito
// --------------------------------------------------------------------------------------------- //

/// `receber_conta.pendencia`: por que a nota do lançamento deixou de valer.
///
/// - `cancelada`: a NFS-e foi cancelada;
/// - `envio_cancelado`: a DPS em contingência foi cancelada, e a SEFIN não a tem;
/// - `conferir`: idem, mas sem a confirmação da SEFIN (a nota ainda pode aparecer autorizada);
/// - `recusada`: a SEFIN recusou a DPS que estava em contingência.
const PENDENCIAS: [(&str, &str); 4] = [
    ("cancelada", "cancelada"),
    ("envio_cancelado", "com o envio cancelado"),
    ("conferir", "com o envio cancelado, sem a confirmação da SEFIN,"),
    ("recusada", "recusada pela SEFIN"),
];

/// "NFS-e nº 118, cancelada em 22/12/2026".
fn nota_da_pendencia(m: &Mes) -> String {
    let motivo = PENDENCIAS.iter().find(|p| p.0 == m.pendencia).map_or("sem efeito", |p| p.1);
    let dia = if m.pendencia_em.is_empty() { String::new() } else { format!(" em {}", dia_br(&m.pendencia_em)) };
    format!("{}, {motivo}{dia}", nome_da_nota(&m.nota_chave, &m.nota_numero))
}

/// A observação do lançamento com o histórico da nota que ele tinha, dentro do limite do campo.
fn com_historico(observacao: &str, prefixo: &str, m: &Mes) -> String {
    let linha = format!("{prefixo} {}.", nota_da_pendencia(m));
    if observacao.contains(&linha) {
        return observacao.to_string();
    }
    let juntas = if observacao.is_empty() { linha } else { format!("{observacao}\n{linha}") };
    if juntas.chars().count() > MAX_OBSERVACAO { observacao.to_string() } else { juntas }
}

/// O que a pessoa decidiu sobre uma nota sem efeito:
///
/// - `credito`: o que foi recebido sai da conta e vira crédito de cliente, para usar em outra nota como
///   forma de pagamento, e o que estava agendado é cancelado;
/// - `devedor`: nada foi recebido, e o cliente continua devendo: vira saldo devedor;
/// - `devolver`: o valor foi devolvido, ou não entrou: os pagamentos são estornados e os lançamentos,
///   cancelados, com o motivo.
///
/// O pagamento feito com crédito de cliente é sempre estornado: o valor volta para o crédito de origem.
pub(crate) fn resolver_pendencia_em(
    con: &Connection, ctx: &Ctx, prestador: &str, nota: &str, destino: &str, motivo_: &str,
) -> Res<Value> {
    let motivo_da_pessoa = match destino {
        CREDITO | DEVEDOR => String::new(),
        "devolver" => motivo(motivo_, "da devolução")?,
        _ => return Err(Erro::valor("Escolha o que fazer com a pendência.")),
    };
    let hoje = ctx.hoje.format("%Y-%m-%d").to_string();
    let meses = con
        .prepare(&format!(
            "{SQL_MES} WHERE c.prestador = ?1 AND c.nota_chave = ?2 AND c.pendencia <> '' AND c.cancelada = 0
             GROUP BY c.id ORDER BY c.vencimento, c.id"
        ))?
        .query_map([prestador, nota], |r| mes_da_linha(r, &hoje))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let Some(primeiro) = meses.first() else {
        return Err(Erro::valor("Esta pendência já foi resolvida."));
    };
    let recebido: i64 = meses.iter().map(|m| m.recebido).sum();
    if destino == DEVEDOR && recebido > 0 {
        return Err(Erro::valor("Esta nota tem pagamentos recebidos: deixe o valor como crédito de cliente ou devolva."));
    }
    let da_nota = nome_da_nota(&primeiro.nota_chave, &primeiro.nota_numero);
    let nome = format!("{} da {da_nota}", if destino == CREDITO { "Crédito" } else { "Cobrança" });
    let sem_nota = format!("{}.", nota_da_pendencia(primeiro));
    let estornar = |id: i64, so_do_credito: bool, motivo: &str| {
        con.execute(
            "UPDATE receber_pagamento SET estornado = 1, estornado_em = ?3, estornado_por = ?4,
                    motivo_estorno = ?5
             WHERE prestador = ?1 AND conta = ?2 AND estornado = 0 AND (credito <> 0 OR NOT ?6)",
            params![prestador, id, ctx.agora, ctx.quem, motivo, so_do_credito],
        )
    };
    let mut virou_credito = 0;
    // Sem a nota, o que ela tinha continua num lançamento só. O menor id: ver `registro` em banco.rs.
    let registro = if destino == CREDITO { 0 } else { meses.iter().map(|m| m.id).min().unwrap_or(0) };
    let conta = conta_em(con, prestador, primeiro.conta)?;
    let guarda = if destino == CREDITO && recebido > 0 {
        let cliente = Cliente { documento: &conta.tomador, nome: &conta.tomador_nome };
        Some(guarda_do_credito(con, ctx, prestador, &cliente)?)
    } else {
        None
    };
    for m in &meses {
        let motivo = if motivo_da_pessoa.is_empty() { &sem_nota } else { &motivo_da_pessoa };
        estornar(m.id, destino == CREDITO, motivo)?;
        let em_dinheiro = if destino == CREDITO { mes_em(con, ctx, prestador, m.id)?.recebido } else { 0 };
        con.execute(
            "UPDATE receber_pagamento SET nota_chave = '', nota_numero = ''
             WHERE prestador = ?1 AND conta = ?2 AND estornado = 0",
            params![prestador, m.id],
        )?;
        let cancelar = em_dinheiro == 0 && destino != DEVEDOR;
        virou_credito += em_dinheiro;
        // Sem nota, o que era de produção volta a valer nos dois ambientes; o de homologação continua
        // só nela (em produção existe o original).
        con.execute(
            "UPDATE receber_conta SET nota_chave = '', nota_numero = '', pendencia = '', pendencia_em = '',
                    ambiente = CASE ambiente WHEN '1' THEN '' ELSE ambiente END, observacao = ?3,
                    cancelada = ?4, motivo_cancelamento = ?5, alterado_em = ?6,
                    tipo = ?7, valor = ?8, descricao = CASE descricao WHEN '' THEN ?9 ELSE descricao END,
                    grupo = ?10, registro = ?11
             WHERE prestador = ?1 AND id = ?2",
            params![
                prestador, m.id, com_historico(&m.observacao, "Era da", m), cancelar,
                if cancelar { motivo.as_str() } else { "" }, ctx.agora,
                if em_dinheiro > 0 { CREDITO } else { DEVEDOR },
                if em_dinheiro > 0 { em_dinheiro } else { m.valor }, nome,
                guarda.filter(|_| em_dinheiro > 0).unwrap_or(m.conta), registro
            ],
        )?;
    }
    let resolvida = match destino {
        CREDITO => format!("{} como crédito de cliente", reais(virou_credito)),
        DEVEDOR => "continua como saldo devedor".into(),
        _ => format!("{} estornados. Motivo: {motivo_da_pessoa}", reais(recebido)),
    };
    anotar(con, ctx, prestador, primeiro.conta, &primeiro.registro(), "Pendência resolvida", &resolvida)?;
    registro::info(
        LOG,
        &format!(
            "Pendência resolvida: {} de {} lançamento(s) da {}: {} (prestador={}).",
            reais(recebido), meses.len(), nota_da_pendencia(primeiro),
            match destino {
                CREDITO | DEVEDOR => resolvida.as_str(),
                _ => "estornado",
            },
            mascarar(prestador)
        ),
    );
    Ok(json!({
        "ids": meses.iter().map(|m| m.id).collect::<Vec<_>>(), "conta": primeiro.conta,
        "recebido": recebido, "credito": virou_credito,
    }))
}

/// O que mudou numa nota com lançamentos.
#[derive(Debug, Clone)]
enum Mudanca {
    /// Saiu da contingência ou foi substituída: os lançamentos seguem na nota nova. `antes`: quanto valia
    /// a anterior (sem saber, vale a soma dos lançamentos).
    Trocar { de: String, para: NotaResumo, antes: Option<i64> },
    /// Perdeu o efeito.
    Pendente { nota: String, motivo: &'static str, em: String },
}

/// Põe os lançamentos de acordo com o que aconteceu com as notas deles: termina os vínculos que uma
/// queda interrompeu, troca a chave provisória da nota que saiu da contingência, passa os da substituída
/// para a substituta e manda para PENDÊNCIAS os da que perdeu o efeito. Devolve as notas que foram para
/// PENDÊNCIAS agora. Nunca falha: o que não der agora fica para a próxima vez.
pub fn acertar(prestador: &str) -> Vec<String> {
    let prestador = so_doc(prestador);
    if prestador.is_empty() {
        return Vec::new();
    }
    let ctx = Ctx::automatico();
    let mut pendentes = Vec::new();
    let r = (|| -> Res<()> {
        for protocolo in vinculos_parados(&prestador)? {
            if let Err(e) = gravar_vinculo(&ctx, &prestador, &protocolo) {
                registro::aviso(LOG, &format!("Vínculo de pagamentos ainda por concluir: {}", e.msg));
            }
        }
        // A substituta também pode ter sido cancelada ou substituída: uma volta para cada.
        for _ in 0..10 {
            let mudancas = mudancas_das_notas(&ctx, &prestador)?;
            if mudancas.is_empty() {
                break;
            }
            em_transacao(|con| {
                for m in &mudancas {
                    if aplicar_mudanca(con, &ctx, &prestador, m)? > 0
                        && let Mudanca::Pendente { nota, .. } = m
                    {
                        pendentes.push(nota.clone());
                    }
                }
                Ok(())
            })?;
        }
        Ok(())
    })();
    if let Err(e) = r {
        registro::aviso(
            LOG,
            &format!("Conferência das notas dos lançamentos não terminou: {} (prestador={}).", e.msg, mascarar(&prestador)),
        );
    }
    pendentes
}

fn vinculos_parados(prestador: &str) -> Res<Vec<String>> {
    let con = banco::conn()?;
    let todos = con
        .prepare_cached("SELECT protocolo FROM receber_vinculo WHERE prestador = ?1")?
        .query_map([prestador], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let agora = em_curso();
    Ok(todos.into_iter().filter(|p| !agora.contains(p)).collect())
}

/// Só leitura: compara cada nota dos lançamentos que valem com a emissão (na contingência) ou o Cofre.
fn mudancas_das_notas(ctx: &Ctx, prestador: &str) -> Res<Vec<Mudanca>> {
    let con = banco::conn()?;
    let notas: Vec<(String, String)> = con
        .prepare_cached(
            "SELECT DISTINCT nota_chave, pendencia FROM receber_conta
             WHERE prestador = ?1 AND nota_chave <> '' AND cancelada = 0",
        )?
        .query_map([prestador], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut mudancas = Vec::new();
    let mut do_cofre = Vec::new();
    for (chave, atual) in &notas {
        let Some(protocolo) = chave.strip_prefix(NA_FILA) else {
            do_cofre.push((chave.as_str(), atual.as_str()));
            continue;
        };
        let motivo = match emissao_do_protocolo(&con, prestador, protocolo)? {
            Some(e) if e.situacao == "emitida" => {
                match NotaResumo::do_cofre(prestador, &e.chave) {
                    Ok(para) => mudancas.push(Mudanca::Trocar { de: chave.clone(), para, antes: None }),
                    Err(e) => registro::aviso(LOG, &format!("Nota da contingência ainda sem os pagamentos: {}", e.msg)),
                }
                continue;
            }
            Some(e) => match e.situacao.as_str() {
                "cancelada" => "envio_cancelado",
                "cancelada_conferir" => "conferir",
                "rejeitada" => "recusada",
                _ => continue,
            },
            None => "envio_cancelado",
        };
        if atual != motivo {
            mudancas.push(Mudanca::Pendente { nota: chave.clone(), motivo, em: ctx.agora.clone() });
        }
    }
    drop(con);
    let chaves: Vec<&str> = do_cofre.iter().map(|n| n.0).collect();
    let achadas = cofre::notas_por_chaves(prestador, &chaves)?;
    for (chave, atual) in do_cofre {
        let Some(nota) = achadas.get(chave) else { continue };
        if !nota.subst_por.is_empty() {
            // Sem a substituta no Cofre, espera a próxima sincronização.
            if let Some(nova) = cofre::nota_por_chave(prestador, &nota.subst_por)? {
                mudancas.push(Mudanca::Trocar {
                    de: chave.into(),
                    para: NotaResumo::da_nota(&nova)?,
                    antes: Some(centavos_de(cofre::valor_a_receber(nota)?)),
                });
            }
        } else if nota.cancelada && atual.is_empty() {
            let em = cofre::data_do_cancelamento(prestador, chave)?.unwrap_or_else(|| ctx.agora.clone());
            mudancas.push(Mudanca::Pendente { nota: chave.into(), motivo: "cancelada", em });
        }
    }
    Ok(mudancas)
}

/// Quantos lançamentos mudaram (0 = outra passada já tinha feito).
fn aplicar_mudanca(con: &Connection, ctx: &Ctx, prestador: &str, mudanca: &Mudanca) -> Res<usize> {
    let (n, texto) = match mudanca {
        Mudanca::Pendente { nota, motivo, em } => {
            let mut meses = meses_da_nota(con, ctx, prestador, nota)?;
            meses.retain(|m| m.pendencia != *motivo);
            let n = con.execute(
                "UPDATE receber_conta SET pendencia = ?3, pendencia_em = ?4, alterado_em = ?5
                 WHERE prestador = ?1 AND nota_chave = ?2 AND cancelada = 0 AND pendencia <> ?3",
                params![prestador, nota, motivo, em, ctx.agora],
            )?;
            let motivo = PENDENCIAS.iter().find(|p| p.0 == *motivo).map_or("sem efeito", |p| p.1).trim_end_matches(',');
            anotar_registros(con, ctx, prestador, &meses, "Foi para PENDÊNCIAS", |valor| {
                format!("Nota {motivo}: {}", reais(valor))
            })?;
            (n, format!("{n} lançamento(s) em PENDÊNCIAS: a nota deles ficou sem efeito ({motivo})"))
        }
        Mudanca::Trocar { de, para, antes } => {
            let antiga = meses_da_nota(con, ctx, prestador, de)?.into_iter().next();
            let n = trocar_nota(con, ctx, prestador, de, para, *antes)?;
            if let Some(m) = antiga.filter(|_| n > 0) {
                let era = nome_da_nota(de, &m.nota_numero);
                let (acao, detalhe) = if de.starts_with(NA_FILA) {
                    ("Nota autorizada", format!("Era a {era}, em contingência"))
                } else {
                    ("Nota substituída", format!("No lugar da {era}"))
                };
                let nova = Mes { nota_chave: para.chave.clone(), nota_numero: para.numero.clone(), ..m };
                anotar(con, ctx, prestador, nova.conta, &nova.registro(), acao, &detalhe)?;
            }
            (n, format!("{n} lançamento(s) seguem agora na {}", para.rotulo()))
        }
    };
    if n > 0 {
        registro::info(LOG, &format!("{texto} (prestador={}).", mascarar(prestador)));
    }
    Ok(n)
}

/// Os lançamentos de uma nota passam para outra. A diferença de valor entra no último em aberto; sem
/// nenhum, o que faltou vence hoje. Abaixo do que já foi recebido, o lançamento fica no recebido.
fn trocar_nota(
    con: &Connection, ctx: &Ctx, prestador: &str, de: &str, para: &NotaResumo, antes: Option<i64>,
) -> Res<usize> {
    let hoje = ctx.hoje.format("%Y-%m-%d").to_string();
    let todos = con
        .prepare(&format!(
            "{SQL_MES} WHERE c.prestador = ?1 AND c.nota_chave = ?2 GROUP BY c.id ORDER BY c.vencimento, c.id"
        ))?
        .query_map([prestador, de], |r| mes_da_linha(r, &hoje))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let meses: Vec<&Mes> = todos.iter().filter(|m| !m.cancelada).collect();
    let Some(primeiro) = meses.first() else { return Ok(0) };
    con.execute(
        "UPDATE receber_conta SET nota_chave = ?3, nota_numero = ?4, pendencia = '', pendencia_em = '',
                alterado_em = ?5
         WHERE prestador = ?1 AND nota_chave = ?2",
        params![prestador, de, para.chave, para.numero, ctx.agora],
    )?;
    con.execute(
        "UPDATE receber_pagamento SET nota_chave = ?3, nota_numero = ?4
         WHERE prestador = ?1 AND nota_chave = ?2",
        params![prestador, de, para.chave, para.numero],
    )?;
    let mut diferenca = para.valor - antes.unwrap_or_else(|| todos.iter().map(|m| m.valor).sum());
    let mudar = |id: i64, valor: i64| {
        con.execute("UPDATE receber_conta SET valor = ?3 WHERE prestador = ?1 AND id = ?2", params![prestador, id, valor])
    };
    if diferenca > 0 {
        match meses.iter().rev().find(|m| m.valor > m.recebido) {
            Some(m) => {
                mudar(m.id, m.valor + diferenca)?;
            }
            None => {
                let linha = NovoAgendamento { valor: diferenca, vencimento: hoje.clone(), observacao: String::new() };
                lancar_da_nota(con, ctx, prestador, primeiro.conta, para, &linha)?;
            }
        }
    }
    for m in meses.iter().rev() {
        let tira = (m.valor - m.recebido).min(-diferenca);
        if tira <= 0 {
            continue;
        }
        diferenca += tira;
        if m.valor == tira {
            con.execute("DELETE FROM receber_pagamento WHERE prestador = ?1 AND conta = ?2", params![prestador, m.id])?;
            con.execute("DELETE FROM receber_conta WHERE prestador = ?1 AND id = ?2", params![prestador, m.id])?;
        } else {
            mudar(m.id, m.valor - tira)?;
        }
    }
    Ok(meses.len())
}

// --------------------------------------------------------------------------------------------- //
// O cadastro mudou
// --------------------------------------------------------------------------------------------- //

/// O serviço foi salvo no cadastro: o novo ganha a conta de pagamento dele, zerada. Mudou de nome, a conta
/// que ainda tem o nome dele acompanha; a que a pessoa renomeou fica como está.
pub(crate) fn servico_salvo_em(
    con: &Connection, prestador: &str, tomador: &str, servico: &str, nome: &str,
) -> Res<()> {
    let (prestador, tomador) = (so_doc(prestador), so_doc(tomador));
    if servico.is_empty() || tomador.is_empty() {
        return Ok(());
    }
    let ctx = Ctx::agora();
    let servico = Servico { codigo: servico.into(), nome: nome.into() };
    let atual = con
        .prepare_cached(&format!("{SQL_CONTA} WHERE prestador = ?1 AND tomador = ?2 AND servico = ?3"))?
        .query_row(params![prestador, tomador, servico.codigo], conta_da_linha)
        .optional()?;
    let Some(c) = atual else {
        let nome = nome_do_cadastro(con, &prestador, &tomador)?;
        let cliente = Cliente { documento: &tomador, nome: &nome };
        let id = abrir_conta_do_servico(con, &ctx, &prestador, &cliente, &servico)?;
        registro::info(
            LOG,
            &format!(
                "Conta de pagamento {id} do serviço {} aberta: cliente={} (prestador={}).",
                servico.codigo, mascarar(&tomador), mascarar(&prestador)
            ),
        );
        return Ok(());
    };
    let do_servico = servico.nome_da_conta();
    if c.servico_nome == do_servico {
        return Ok(());
    }
    let novo = if c.nome == c.servico_nome {
        let cliente = Cliente { documento: &tomador, nome: &c.tomador_nome };
        let usados = contas_do_cliente(con, &prestador, &cliente)?
            .into_iter()
            .filter(|o| o.id != c.id)
            .map(|o| o.nome)
            .collect();
        nome_livre(&usados, &do_servico)
    } else {
        c.nome.clone()
    };
    con.execute(
        "UPDATE receber_grupo SET servico_nome = ?2, nome = ?3 WHERE id = ?1",
        params![c.id, do_servico, novo],
    )?;
    let mudou = diferencas(&[("serviço", c.servico_nome, do_servico), ("nome", c.nome, novo)]);
    anotar(con, &ctx, &prestador, c.id, "", "Conta alterada", &mudou)
}

/// O nome do cliente no cadastro ou, em branco lá, o documento dele.
fn nome_do_cadastro(con: &Connection, prestador: &str, tomador: &str) -> Res<String> {
    let arquivo = crate::caminhos::chave_logica(&crate::cadastro::config_tomador_file(prestador, tomador));
    let nome: Option<String> = con
        .query_row(
            "SELECT valor FROM config WHERE arquivo = ?1 AND secao = 'toma' AND opcao = 'xNome'",
            [arquivo],
            |r| r.get(0),
        )
        .optional()?;
    Ok(nome_ou_documento(nome.as_deref().unwrap_or(""), tomador))
}

fn nome_ou_documento(nome: &str, documento: &str) -> String {
    match nome.trim() {
        "" => crate::texto::format_documento(documento),
        n => n.to_string(),
    }
}

/// Os serviços do cadastro que ainda não têm conta de pagamento: (cliente, serviço).
fn servicos_sem_conta(con: &Connection, prestador: &str) -> Res<Vec<(String, Servico)>> {
    let com_conta = con
        .prepare_cached("SELECT tomador, servico FROM receber_grupo WHERE prestador = ?1 AND servico <> ''")?
        .query_map([prestador], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<HashSet<(String, String)>>>()?;
    Ok(crate::cadastro::servicos_em(con, prestador)?
        .into_iter()
        .filter(|(tomador, codigo, _)| {
            !tomador.is_empty() && !com_conta.contains(&(tomador.clone(), codigo.clone()))
        })
        .map(|(tomador, codigo, nome)| (tomador, Servico { codigo, nome }))
        .collect())
}

/// Todo serviço do cadastro tem a conta de pagamento dele. Cobre os que não passaram por
/// [servico_salvo_em]: os de antes desta regra, os importados e os de um backup restaurado.
fn contas_dos_servicos(prestador: &str) {
    if prestador.is_empty() {
        return;
    }
    let r = (|| -> Res<usize> {
        if servicos_sem_conta(&banco::conn()?, prestador)?.is_empty() {
            return Ok(0);
        }
        em_transacao(|con| completar_contas_em(con, &Ctx::automatico(), prestador))
    })();
    match r {
        Ok(0) => {}
        Ok(n) => registro::info(
            LOG,
            &format!("{n} conta(s) de pagamento aberta(s) para serviços do cadastro (prestador={}).", mascarar(prestador)),
        ),
        Err(e) => registro::aviso(
            LOG,
            &format!("Contas dos serviços ainda por abrir: {} (prestador={}).", e.msg, mascarar(prestador)),
        ),
    }
}

fn completar_contas_em(con: &Connection, ctx: &Ctx, prestador: &str) -> Res<usize> {
    let faltam = servicos_sem_conta(con, prestador)?;
    let nomes: HashMap<String, String> = crate::cadastro::list_tomadores_em(con, prestador)?
        .into_iter()
        .map(|t| (t.documento, t.xNome))
        .collect();
    for (tomador, servico) in &faltam {
        let nome = nome_ou_documento(nomes.get(tomador).map_or("", String::as_str), tomador);
        abrir_conta_do_servico(con, ctx, prestador, &Cliente { documento: tomador, nome: &nome }, servico)?;
    }
    Ok(faltam.len())
}

/// O serviço (ou, sem `servico`, o cliente) foi excluído do cadastro. A conta dele sai se nunca foi
/// usada; com lançamentos, fica, mas sem o código: o próximo serviço novo o reaproveita, e os lançamentos
/// antigos não podem ir junto. Do cliente excluído, saem todas as contas vazias.
pub(crate) fn servico_excluido_em(
    con: &Connection, prestador: &str, tomador: &str, servico: Option<&str>,
) -> Res<()> {
    let (prestador, tomador) = (so_doc(prestador), so_doc(tomador));
    let sairam = con.execute(
        "DELETE FROM receber_grupo
         WHERE prestador = ?1 AND tomador = ?2 AND (?3 IS NULL OR (servico = ?3 AND servico <> ''))
           AND NOT EXISTS (SELECT 1 FROM receber_conta c WHERE c.grupo = receber_grupo.id)",
        params![prestador, tomador, servico],
    )?;
    con.execute(
        "UPDATE receber_grupo SET servico = ''
         WHERE prestador = ?1 AND tomador = ?2 AND servico <> '' AND (?3 IS NULL OR servico = ?3)",
        params![prestador, tomador, servico],
    )?;
    if sairam > 0 {
        soltar_historico(con, &prestador)?;
    }
    Ok(())
}

/// O documento ou o nome do cliente mudou no cadastro: as contas e o histórico vão junto.
pub(crate) fn cliente_alterado_em(
    con: &Connection, prestador: &str, antigo: &str, novo: &str, nome: Option<&str>,
) -> Res<()> {
    let (prestador, antigo, novo) = (so_doc(prestador), so_doc(antigo), so_doc(novo));
    if antigo != novo {
        // Sobras de um cliente já excluído com o documento novo não brigam com as que chegam.
        servico_excluido_em(con, &prestador, &novo, None)?;
    }
    let nome = nome.map(str::trim).filter(|n| !n.is_empty());
    for tabela in ["receber_grupo", "receber_historico"] {
        con.execute(
            &format!(
                "UPDATE {tabela} SET tomador = ?3, tomador_nome = COALESCE(?4, tomador_nome)
                 WHERE prestador = ?1 AND tomador = ?2 AND (tomador <> ?3 OR tomador_nome <> COALESCE(?4, tomador_nome))"
            ),
            params![prestador, antigo, novo, nome],
        )?;
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------- //
// Bases anteriores
// --------------------------------------------------------------------------------------------- //

/// Leva as tabelas dos formatos anteriores (nenhum publicado: pacotes de teste de 17 a 21/12/2026) para
/// o atual. Idempotente; `banco::criar_tabelas` chama dentro de um SAVEPOINT, ou tudo ou nada.
///
/// - 17/12: lançamentos soltos, com cliente e serviço em cada um (sem `grupo`);
/// - 19/12: um grupo por serviço, com o nome dele;
/// - 21/12: contas de pagamento (`receber_conta_pagamento`) que reuniam vários serviços;
/// - até 22/12: contas de homologação separadas das de produção (`receber_grupo.teste`) e, no mesmo dia,
///   todo lançamento com o ambiente em que foi criado (`receber_conta.teste`), nenhuma pendência e os
///   lançamentos à mão com o mês no lugar do nome, sem crédito de cliente. Depois, sem histórico e com a
///   conta de um serviço igual às feitas à mão. Por fim, com o crédito de cliente dentro das contas;
/// - até 23/12: cada lançamento à mão com um vencimento só (sem `registro`), e o crédito usado e excluído
///   com outros nomes no histórico.
pub(crate) fn atualizar_tabelas(con: &Connection) -> Res<()> {
    let credito_nas_contas = !tem_coluna(con, "receber_grupo", "credito")?;
    if credito_nas_contas {
        con.execute_batch("ALTER TABLE receber_grupo ADD COLUMN credito INTEGER NOT NULL DEFAULT 0;")?;
    }
    let sem_registro = !tem_coluna(con, "receber_conta", "registro")?;
    if sem_registro {
        con.execute_batch("ALTER TABLE receber_conta ADD COLUMN registro INTEGER NOT NULL DEFAULT 0;")?;
    }
    let sem_historico = !tem_tabela(con, "receber_historico")?;
    if sem_historico {
        con.execute_batch(
            "CREATE TABLE receber_historico (
                 id INTEGER PRIMARY KEY,
                 prestador TEXT NOT NULL,
                 conta INTEGER NOT NULL,
                 conta_nome TEXT NOT NULL,
                 tomador TEXT NOT NULL,
                 tomador_nome TEXT NOT NULL,
                 alvo TEXT NOT NULL,
                 acao TEXT NOT NULL,
                 detalhe TEXT NOT NULL,
                 quando TEXT NOT NULL,
                 quem TEXT NOT NULL
             );
             CREATE INDEX receber_historico_conta ON receber_historico (prestador, conta, quando);
             CREATE INDEX receber_historico_cliente ON receber_historico (prestador, tomador, quando);",
        )?;
    }
    if !tem_coluna(con, "receber_pagamento", "credito")? {
        con.execute_batch("ALTER TABLE receber_pagamento ADD COLUMN credito INTEGER NOT NULL DEFAULT 0;")?;
    }
    if !tem_coluna(con, "receber_conta", "pendencia")? {
        con.execute_batch(
            "ALTER TABLE receber_conta ADD COLUMN pendencia TEXT NOT NULL DEFAULT '';
             ALTER TABLE receber_conta ADD COLUMN pendencia_em TEXT NOT NULL DEFAULT '';",
        )?;
    }
    if !tem_coluna(con, "receber_grupo", "servico_nome")? {
        con.execute_batch("ALTER TABLE receber_grupo ADD COLUMN servico_nome TEXT NOT NULL DEFAULT '';")?;
        separar_contas(con)?;
    }
    if !tem_coluna(con, "receber_conta", "grupo")? {
        con.execute_batch(
            "ALTER TABLE receber_conta ADD COLUMN grupo INTEGER NOT NULL DEFAULT 0;
             DROP INDEX IF EXISTS receber_conta_cliente;
             CREATE INDEX receber_conta_grupo ON receber_conta (grupo, vencimento);",
        )?;
    }
    juntar_ambientes(con)?;
    agrupar_antigos(con)?;
    ambiente_so_da_nota(con)?;
    tipos_de_lancamento(con)?;
    con.execute_batch(
        "CREATE INDEX IF NOT EXISTS receber_pagamento_credito
             ON receber_pagamento (credito) WHERE credito <> 0;
         CREATE UNIQUE INDEX IF NOT EXISTS receber_grupo_do_servico
             ON receber_grupo (prestador, tomador, servico) WHERE servico <> '';",
    )?;
    if sem_historico {
        contas_de_servico(con)?;
        historico_anterior(con)?;
    }
    if credito_nas_contas {
        tirar_credito_das_contas(con)?;
    }
    if sem_registro {
        con.execute_batch(
            "UPDATE receber_historico SET acao = 'Crédito utilizado' WHERE acao = 'Crédito usado';
             UPDATE receber_historico SET acao = 'Crédito descontado'
                 WHERE acao IN ('Crédito excluído', 'Baixa no crédito');",
        )?;
    }
    Ok(())
}

/// O crédito de cliente deixa de ficar numa conta: os de cada cliente, de qualquer conta dele, vão para a
/// guarda, com o que o histórico conta deles. A conta "CRÉDITO DE CLIENTE", que o programa criava só para
/// isso, sai se não sobrou nada nela.
fn tirar_credito_das_contas(con: &Connection) -> Res<()> {
    let contas = con
        .prepare(
            "SELECT id, prestador, tomador, tomador_nome, criado_em, criado_por,
                    servico_nome = '' AND nome = 'CRÉDITO DE CLIENTE'
             FROM receber_grupo g
             WHERE (servico_nome = '' AND nome = 'CRÉDITO DE CLIENTE')
                OR EXISTS (SELECT 1 FROM receber_conta c WHERE c.grupo = g.id AND c.tipo = 'credito')
             ORDER BY id",
        )?
        .query_map([], |r| {
            let ctx = Ctx { hoje: NaiveDate::MIN, agora: r.get(4)?, quem: r.get(5)? };
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, ctx, r.get(6)?))
        })?
        .collect::<rusqlite::Result<Vec<(i64, String, String, String, Ctx, bool)>>>()?;
    for (id, prestador, documento, nome, ctx, dos_creditos) in &contas {
        let guarda = guarda_do_credito(con, ctx, prestador, &Cliente { documento, nome })?;
        con.execute("UPDATE receber_conta SET grupo = ?2 WHERE grupo = ?1 AND tipo = 'credito'", [id, &guarda])?;
        con.execute(
            "UPDATE receber_historico SET conta = ?2, conta_nome = ''
             WHERE conta = ?1 AND acao IN ('Crédito incluído', 'Crédito alterado', 'Crédito usado', 'Baixa no crédito')",
            [id, &guarda],
        )?;
        let vazia = *dos_creditos
            && !con.query_row("SELECT EXISTS(SELECT 1 FROM receber_conta WHERE grupo = ?1)", [id], |r| {
                r.get::<_, bool>(0)
            })?;
        if vazia {
            con.execute("DELETE FROM receber_historico WHERE conta = ?1 AND acao = 'Conta criada'", [id])?;
            con.execute("UPDATE receber_historico SET conta = ?2, conta_nome = '' WHERE conta = ?1", [id, &guarda])?;
            con.execute("DELETE FROM receber_grupo WHERE id = ?1", [id])?;
        }
    }
    if !contas.is_empty() {
        registro::info(LOG, &format!("Crédito de cliente à parte das contas de pagamento: saiu de {} conta(s).", contas.len()));
    }
    Ok(())
}

fn tem_tabela(con: &Connection, nome: &str) -> Res<bool> {
    Ok(con.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [nome],
        |r| r.get(0),
    )?)
}

fn prestadores_com_contas(con: &Connection) -> Res<Vec<String>> {
    Ok(con
        .prepare("SELECT DISTINCT prestador FROM receber_grupo")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Separa as contas de serviço das de controle: é de serviço a que a pessoa fez com o nome de um serviço
/// que ainda não tem conta e a que tem notas.
fn contas_de_servico(con: &Connection) -> Res<()> {
    for prestador in prestadores_com_contas(con)? {
        for (tomador, servico) in servicos_sem_conta(con, &prestador)? {
            con.execute(
                "UPDATE receber_grupo SET servico = ?3, servico_nome = ?4 WHERE id = (
                     SELECT MIN(id) FROM receber_grupo
                     WHERE prestador = ?1 AND tomador = ?2 AND servico = '' AND nome = ?4)",
                params![prestador, tomador, servico.codigo, servico.nome_da_conta()],
            )?;
        }
    }
    con.execute(
        "UPDATE receber_grupo SET servico_nome = nome
         WHERE servico_nome = '' AND EXISTS (
             SELECT 1 FROM receber_conta c WHERE c.grupo = receber_grupo.id AND c.nota_chave <> '')",
        [],
    )?;
    Ok(())
}

/// O histórico do que já existia, com o que está guardado: quem criou, recebeu, estornou e cancelou.
fn historico_anterior(con: &Connection) -> Res<()> {
    // O que as mudanças acima anotaram repetiria.
    con.execute("DELETE FROM receber_historico", [])?;
    let em = |quando: &str, quem: &str| Ctx { hoje: NaiveDate::MIN, agora: quando.into(), quem: quem.into() };
    let mut linhas = 0;
    for prestador in prestadores_com_contas(con)? {
        let mut anotar = |ctx: Ctx, conta: i64, alvo: &str, acao: &str, detalhe: &str| {
            linhas += 1;
            anotar(con, &ctx, &prestador, conta, alvo, acao, detalhe)
        };
        let contas = con
            .prepare(&format!("{SQL_CONTA} WHERE prestador = ?1 ORDER BY id"))?
            .query_map([&prestador], conta_da_linha)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for c in contas {
            anotar(em(&c.criado_em, &c.criado_por), c.id, "", "Conta criada", &origem_da_conta(&c.servico_nome))?;
        }
        let meses = con
            .prepare(&format!("{SQL_MES} WHERE c.prestador = ?1 GROUP BY c.id ORDER BY c.id"))?
            .query_map([&prestador], |r| mes_da_linha(r, ""))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for m in &meses {
            let (acao, detalhe) = if m.e_credito() {
                ("Crédito incluído", reais(m.valor))
            } else {
                ("Lançamento incluído", format!("{}, vencimento {}", reais(m.valor), dia_br(&m.vencimento)))
            };
            anotar(em(&m.criado_em, &m.criado_por), m.conta, &m.registro(), acao, &detalhe)?;
            if m.cancelada {
                let detalhe = format!("{}. Motivo: {}", reais(m.valor), m.motivo_cancelamento);
                // quem cancelou não ficava guardado
                anotar(em(&m.alterado_em, "usuário não registrado"), m.conta, &m.registro(), "Lançamento cancelado", &detalhe)?;
            }
        }
        let pagamentos = con
            .prepare(&format!("{SQL_PAGAMENTO} WHERE prestador = ?1 ORDER BY id"))?
            .query_map([&prestador], pagamento_da_linha)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let meses: HashMap<i64, &Mes> = meses.iter().map(|m| (m.id, m)).collect();
        for p in pagamentos {
            let Some(m) = meses.get(&p.mes) else { continue };
            let (acao, detalhe) = if p.forma == BAIXA {
                ("Baixa no crédito", format!("{}. Motivo: {}", reais(p.valor), p.observacao))
            } else {
                ("Pagamento recebido", p.texto())
            };
            anotar(em(&p.criado_em, &p.criado_por), m.conta, &m.registro(), acao, &detalhe)?;
            if p.estornado {
                let detalhe = format!("{}. Motivo: {}", p.texto(), p.motivo_estorno);
                anotar(em(&p.estornado_em, &p.estornado_por), m.conta, &m.registro(), "Pagamento estornado", &detalhe)?;
            }
        }
    }
    if linhas > 0 {
        registro::info(LOG, &format!("Histórico de Pagamentos iniciado com {linhas} registro(s) do que já existia."));
    }
    Ok(())
}

/// O lançamento à mão ganha nome (o do mês que ele tinha) e tipo: o que já foi todo recebido e não tem
/// nota é o que o cliente pagou antecipado, um crédito; o resto é saldo devedor.
fn tipos_de_lancamento(con: &Connection) -> Res<()> {
    if tem_coluna(con, "receber_conta", "tipo")? {
        return Ok(());
    }
    con.execute_batch(
        "ALTER TABLE receber_conta ADD COLUMN tipo TEXT NOT NULL DEFAULT 'devedor';
         UPDATE receber_conta SET descricao = CASE substr(referencia, 6, 2)
                WHEN '01' THEN 'Janeiro' WHEN '02' THEN 'Fevereiro' WHEN '03' THEN 'Março'
                WHEN '04' THEN 'Abril' WHEN '05' THEN 'Maio' WHEN '06' THEN 'Junho'
                WHEN '07' THEN 'Julho' WHEN '08' THEN 'Agosto' WHEN '09' THEN 'Setembro'
                WHEN '10' THEN 'Outubro' WHEN '11' THEN 'Novembro' WHEN '12' THEN 'Dezembro'
                ELSE 'Lançamento' END || '/' || substr(referencia, 1, 4)
         WHERE nota_chave = '' AND trim(descricao) = '';",
    )?;
    let creditos = con.execute(
        "UPDATE receber_conta SET tipo = 'credito'
         WHERE nota_chave = '' AND cancelada = 0
           AND valor = (SELECT SUM(p.valor) FROM receber_pagamento p
                        WHERE p.conta = receber_conta.id AND p.estornado = 0)
           AND NOT EXISTS (SELECT 1 FROM receber_pagamento p
                           WHERE p.conta = receber_conta.id AND p.estornado = 0 AND p.nota_chave <> '')",
        [],
    )?;
    if creditos > 0 {
        registro::info(
            LOG,
            &format!("{creditos} lançamento(s) já recebido(s) e sem nota viraram crédito de cliente."),
        );
    }
    Ok(())
}

fn tem_coluna(con: &Connection, tabela: &str, coluna: &str) -> Res<bool> {
    Ok(con.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        [tabela, coluna],
        |r| r.get(0),
    )?)
}

/// Falta alguma mudança de [atualizar_tabelas]?
pub(crate) fn tabelas_antigas(con: &Connection) -> Res<bool> {
    Ok(!tem_tabela(con, "receber_historico")?
        || !tem_coluna(con, "receber_grupo", "servico_nome")?
        || !tem_coluna(con, "receber_grupo", "credito")?
        || !tem_coluna(con, "receber_conta", "grupo")?
        || tem_coluna(con, "receber_grupo", "teste")?
        || !tem_coluna(con, "receber_conta", "ambiente")?
        || !tem_coluna(con, "receber_conta", "pendencia")?
        || !tem_coluna(con, "receber_conta", "tipo")?
        || !tem_coluna(con, "receber_conta", "registro")?
        || !tem_coluna(con, "receber_pagamento", "credito")?
        || !con.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'receber_grupo_do_servico')",
            [],
            |r| r.get::<_, bool>(0),
        )?
        || con.query_row("SELECT EXISTS(SELECT 1 FROM receber_conta WHERE grupo = 0)", [], |r| r.get(0))?)
}

/// Cada grupo (um serviço, ou o que não era de nenhum) passa a ser a própria conta de pagamento. O nome
/// da conta antiga fica com o serviço que estava sozinho nela, a não ser que fosse só o nome do cliente
/// (o automático); dividindo a conta, cada serviço leva o nome dele e o "SEM SERVIÇO", o da conta. A
/// conta que estava vazia continua, sem serviço.
fn separar_contas(con: &Connection) -> Res<()> {
    struct Grupo {
        id: i64,
        /// Prestador, cliente (documento ou nome) e ambiente: onde o nome não se repete.
        dono: (String, String, bool),
        cliente: String,
        servico: String,
        nome: String,
        conta: i64,
    }
    let dono = |prestador: String, tomador: String, nome: &str, teste: i64| {
        (prestador, if tomador.is_empty() { nome.to_string() } else { tomador }, teste != 0)
    };
    let havia_contas = tem_tabela(con, "receber_conta_pagamento")?;
    let com_conta = tem_coluna(con, "receber_grupo", "pagamento")?;
    let grupos = con
        .prepare(&format!(
            "SELECT id, prestador, tomador, tomador_nome, servico, nome, teste, {} FROM receber_grupo ORDER BY id",
            if com_conta { "pagamento" } else { "0" }
        ))?
        .query_map([], |r| {
            let cliente: String = r.get(3)?;
            Ok(Grupo {
                id: r.get(0)?,
                dono: dono(r.get(1)?, r.get(2)?, &cliente, r.get(6)?),
                cliente: cliente.to_uppercase(),
                servico: r.get(4)?,
                nome: r.get::<_, String>(5)?.to_uppercase(),
                conta: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // (id, dono, nome) das contas antigas.
    let contas: Vec<(i64, (String, String, bool), String)> = if havia_contas {
        con.prepare("SELECT id, prestador, tomador, tomador_nome, nome, teste FROM receber_conta_pagamento ORDER BY id")?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    dono(r.get(1)?, r.get(2)?, &r.get::<_, String>(3)?, r.get(5)?),
                    r.get::<_, String>(4)?.to_uppercase(),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    let mut usados: HashMap<_, HashSet<String>> = HashMap::new();
    for g in &grupos {
        let sozinho = grupos.iter().filter(|o| o.conta == g.conta).count() == 1;
        let sem_nome = g.servico.is_empty() && g.nome == "SEM SERVIÇO";
        let nome = contas
            .iter()
            .find(|c| c.0 == g.conta)
            .map(|c| &c.2)
            .filter(|n| sem_nome || (sozinho && **n != g.cliente))
            .unwrap_or(&g.nome);
        let usados = usados.entry(g.dono.clone()).or_default();
        let nome = nome_livre(usados, nome);
        con.execute(
            "UPDATE receber_grupo SET nome = ?2, servico_nome = ?3 WHERE id = ?1",
            params![g.id, nome, if g.servico.is_empty() { "" } else { &g.nome }],
        )?;
        usados.insert(nome);
    }
    for (id, dono, nome) in &contas {
        if grupos.iter().any(|g| g.conta == *id) {
            continue;
        }
        let usados = usados.entry(dono.clone()).or_default();
        let nome = nome_livre(usados, nome);
        con.execute(
            "INSERT INTO receber_grupo (prestador, tomador, tomador_nome, nome, teste, criado_em, criado_por)
             SELECT prestador, tomador, tomador_nome, ?2, teste, criado_em, criado_por
             FROM receber_conta_pagamento WHERE id = ?1",
            params![id, nome],
        )?;
        usados.insert(nome);
    }
    con.execute_batch("DROP INDEX IF EXISTS receber_grupo_pagamento; DROP TABLE IF EXISTS receber_conta_pagamento;")?;
    if com_conta {
        con.execute_batch("ALTER TABLE receber_grupo DROP COLUMN pagamento;")?;
    }
    if !grupos.is_empty() || !contas.is_empty() {
        registro::info(
            LOG,
            &format!(
                "Contas de pagamento com um serviço cada: {} conta(s) no formato novo ({} antes).",
                grupos.len() + contas.iter().filter(|c| !grupos.iter().any(|g| g.conta == c.0)).count(),
                contas.len()
            ),
        );
    }
    Ok(())
}

/// A conta de homologação e a de produção do mesmo serviço (ou, sem serviço, do mesmo nome) viram uma só,
/// com o nome da de produção. O ambiente passa para cada lançamento.
fn juntar_ambientes(con: &Connection) -> Res<()> {
    if !tem_coluna(con, "receber_grupo", "teste")? {
        return Ok(());
    }
    struct Antiga {
        id: i64,
        /// Prestador e cliente (documento ou nome): onde o nome não se repete.
        dono: (String, String),
        servico: String,
        nome: String,
    }
    con.execute_batch(
        "UPDATE receber_conta SET teste = (SELECT g.teste FROM receber_grupo g WHERE g.id = receber_conta.grupo)
         WHERE grupo IN (SELECT id FROM receber_grupo);
         DROP INDEX IF EXISTS receber_grupo_servico;",
    )?;
    let antigas = con
        .prepare(
            "SELECT id, prestador, CASE tomador WHEN '' THEN tomador_nome ELSE tomador END, servico, nome
             FROM receber_grupo ORDER BY teste, id",
        )?
        .query_map([], |r| {
            Ok(Antiga { id: r.get(0)?, dono: (r.get(1)?, r.get(2)?), servico: r.get(3)?, nome: r.get(4)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut ficam: Vec<Antiga> = Vec::with_capacity(antigas.len());
    let mut juntas = 0;
    for mut a in antigas {
        let igual = ficam.iter().find(|f| {
            f.dono == a.dono
                && f.servico == a.servico
                && (!a.servico.is_empty() || f.nome == a.nome)
        });
        if let Some(f) = igual {
            con.execute("UPDATE receber_conta SET grupo = ?2 WHERE grupo = ?1", [a.id, f.id])?;
            con.execute("DELETE FROM receber_grupo WHERE id = ?1", [a.id])?;
            juntas += 1;
            continue;
        }
        let usados = ficam.iter().filter(|f| f.dono == a.dono).map(|f| f.nome.clone()).collect();
        let nome = nome_livre(&usados, &a.nome);
        if nome != a.nome {
            con.execute("UPDATE receber_grupo SET nome = ?2 WHERE id = ?1", params![a.id, nome])?;
            a.nome = nome;
        }
        ficam.push(a);
    }
    con.execute_batch("ALTER TABLE receber_grupo DROP COLUMN teste;")?;
    registro::info(
        LOG,
        &format!(
            "Contas de pagamento sem separação por ambiente: {} conta(s), {juntas} de homologação juntada(s) à do mesmo serviço.",
            ficam.len()
        ),
    );
    Ok(())
}

/// O lançamento sem nota passa a valer nos dois ambientes, e o que tem nota, só no dela.
fn ambiente_so_da_nota(con: &Connection) -> Res<()> {
    if tem_coluna(con, "receber_conta", "ambiente")? {
        return Ok(());
    }
    con.execute_batch("ALTER TABLE receber_conta ADD COLUMN ambiente TEXT NOT NULL DEFAULT '';")?;
    let com_nota = con.execute(
        "UPDATE receber_conta SET ambiente = CASE teste WHEN 0 THEN '1' ELSE '2' END
         WHERE nota_chave <> '' OR EXISTS (
             SELECT 1 FROM receber_pagamento p WHERE p.conta = receber_conta.id AND p.nota_chave <> '')",
        [],
    )?;
    con.execute_batch("ALTER TABLE receber_conta DROP COLUMN teste;")?;
    if tem_coluna(con, "receber_pagamento", "teste")? {
        con.execute_batch("ALTER TABLE receber_pagamento DROP COLUMN teste;")?;
    }
    let sem_nota: i64 =
        con.query_row("SELECT COUNT(*) FROM receber_conta WHERE ambiente = ''", [], |r| r.get(0))?;
    if com_nota > 0 || sem_nota > 0 {
        registro::info(
            LOG,
            &format!(
                "Lançamentos com o ambiente da nota vinculada: {com_nota} com nota e {sem_nota} sem, que valem nos dois ambientes."
            ),
        );
    }
    Ok(())
}

/// Lançamentos de 17/12 (`grupo = 0`): cada um vai para a conta do seu serviço ou, sem serviço, para uma
/// com o nome da descrição.
fn agrupar_antigos(con: &Connection) -> Res<()> {
    struct Antigo {
        id: i64,
        prestador: String,
        tomador: String,
        tomador_nome: String,
        servico: String,
        servico_nome: String,
        descricao: String,
        referencia: String,
        vencimento: String,
        parcela: i64,
        parcelas: i64,
        nota_numero: String,
        criado_em: String,
        criado_por: String,
    }
    let antigos = con
        .prepare(
            "SELECT id, prestador, tomador, tomador_nome, servico, servico_nome, descricao,
                    referencia, vencimento, parcela, parcelas, nota_numero, criado_em, criado_por
             FROM receber_conta WHERE grupo = 0 ORDER BY id",
        )?
        .query_map([], |r| {
            Ok(Antigo {
                id: r.get(0)?,
                prestador: r.get(1)?,
                tomador: r.get(2)?,
                tomador_nome: r.get(3)?,
                servico: r.get(4)?,
                servico_nome: r.get(5)?,
                descricao: r.get(6)?,
                referencia: r.get(7)?,
                vencimento: r.get(8)?,
                parcela: r.get(9)?,
                parcelas: r.get(10)?,
                nota_numero: r.get(11)?,
                criado_em: r.get(12)?,
                criado_por: r.get(13)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // A conta de cada cliente, serviço e nome desta leva: os lançamentos iguais ficam juntos.
    let mut contas = HashMap::new();
    for a in &antigos {
        // "Aluguel (2/12)" vira "Aluguel" (o número fica em parcela/parcelas) e "NFS-e nº 42" sai
        // (o número da nota já aparece no lançamento).
        let sufixo = format!(" ({}/{})", a.parcela, a.parcelas);
        let descricao = a.descricao.strip_suffix(sufixo.as_str()).unwrap_or(&a.descricao).trim();
        let da_nota = descricao == format!("NFS-e nº {}", a.nota_numero);
        let ctx = Ctx { hoje: NaiveDate::MIN, agora: a.criado_em.clone(), quem: a.criado_por.clone() };
        let cliente = Cliente { documento: &a.tomador, nome: &a.tomador_nome };
        let servico = Servico {
            codigo: a.servico.clone(),
            nome: if !a.servico.is_empty() {
                a.servico_nome.clone()
            } else if da_nota {
                "NOTAS AVULSAS".into()
            } else {
                descricao.into()
            },
        };
        let da_conta = servico.nome_da_conta();
        let chave = (&a.prestador, &a.tomador, &a.tomador_nome, servico.codigo.clone(), servico.nome.to_uppercase());
        let conta = match contas.get(&chave) {
            Some(id) => *id,
            None => {
                let id = if a.servico.is_empty() {
                    conta_de_controle(con, &ctx, &a.prestador, &cliente, &da_conta)?
                } else {
                    abrir_conta_do_servico(con, &ctx, &a.prestador, &cliente, &servico)?
                };
                contas.insert(chave, id);
                id
            }
        };
        let repete = da_nota || descricao.to_uppercase() == conta_em(con, &a.prestador, conta)?.nome;
        let referencia = if a.referencia.is_empty() {
            a.vencimento.chars().take(7).collect()
        } else {
            a.referencia.clone()
        };
        con.execute(
            "UPDATE receber_conta SET grupo = ?2, descricao = ?3, referencia = ?4 WHERE id = ?1",
            params![a.id, conta, if repete { "" } else { descricao }, referencia],
        )?;
    }
    if !antigos.is_empty() {
        registro::info(LOG, &format!("{} lançamento(s) separados por serviço.", antigos.len()));
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------- //
// Testes
// --------------------------------------------------------------------------------------------- //
#[cfg(test)]
mod testes {
    use super::*;

    fn base() -> Connection {
        let con = Connection::open_in_memory().unwrap();
        banco::criar_tabelas(&con).unwrap();
        con
    }

    fn ctx(hoje: &str) -> Ctx {
        Ctx {
            hoje: NaiveDate::parse_from_str(hoje, "%Y-%m-%d").unwrap(),
            agora: format!("{hoje}T10:00:00"),
            quem: "operador".into(),
        }
    }

    const P: &str = "11222333000181";
    const T: &str = "52998224725";
    const OUTRO: &str = "19131243000197";
    const S: &str = "serv1";

    fn ids_de(r: &Value) -> Vec<i64> {
        r["ids"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect()
    }

    fn servico(codigo: &str, nome: &str) -> Servico {
        Servico { codigo: codigo.into(), nome: nome.into() }
    }

    /// A conta de controle ACORDO de um cliente.
    fn controle(con: &Connection, c: &Ctx, tomador: &str) -> i64 {
        conta_de_controle(con, c, P, &Cliente { documento: tomador, nome: "Cliente Exemplo" }, "Acordo").unwrap()
    }

    /// Lançamento à mão na conta ACORDO do cliente `T`, com os campos de `extra` por cima.
    fn lancar_com(con: &Connection, c: &Ctx, extra: Value) -> Res<Value> {
        let mut m = json!({"conta": controle(con, c, T), "descricao": "Aluguel de dezembro", "valor": 100,
                           "vencimento": "2026-12-20"});
        for (k, v) in extra.as_object().unwrap() {
            m[k] = v.clone();
        }
        salvar_mes_em(con, c, P, &m, extra["repetir"].as_i64().unwrap_or(0))
    }

    fn lancar(con: &Connection, c: &Ctx, valor: i64, venc: &str, repetir: i64) -> Vec<i64> {
        ids_de(&lancar_com(con, c, json!({"valor": valor, "vencimento": venc, "repetir": repetir})).unwrap())
    }

    /// Um cliente do cadastro com os serviços (código, nome), como o cadastro grava.
    fn cliente_no_cadastro(con: &Connection, tomador: &str, nome: &str, servicos: &[(&str, &str)]) {
        let gravar = |arquivo: String, secao: &str, opcao: &str, valor: &str| {
            let arquivo = crate::caminhos::chave_logica(&arquivo);
            con.execute("INSERT OR IGNORE INTO arquivo (nome) VALUES (?1)", [&arquivo]).unwrap();
            con.execute("INSERT INTO config VALUES (?1, ?2, ?3, ?4)", [arquivo.as_str(), secao, opcao, valor]).unwrap();
        };
        gravar(crate::cadastro::config_tomador_file(P, tomador), "toma", "xNome", nome);
        for (codigo, nome) in servicos {
            gravar(crate::cadastro::servico_file(P, tomador, codigo), "gui.servico", "nome", nome);
        }
    }

    /// A conta de um serviço do cliente `T`.
    fn da_conta(con: &Connection, servico: &str) -> i64 {
        con.query_row("SELECT id FROM receber_grupo WHERE tomador = ?1 AND servico = ?2", [T, servico], |r| r.get(0)).unwrap()
    }

    /// As ações do histórico, da mais nova para a mais antiga.
    fn acoes(con: &Connection, de: Value) -> Vec<String> {
        let h = historico(con, P, &de).unwrap();
        h["linhas"].as_array().unwrap().iter().map(|l| l["acao"].as_str().unwrap().to_string()).collect()
    }

    fn mes(con: &Connection, c: &Ctx, id: i64) -> Mes {
        mes_em(con, c, P, id).unwrap()
    }

    /// Um registro (`{"nota": chave}` ou `{"lancamento": id}`) como a janela Gerenciar pagamentos o abre.
    fn janela_de(con: &Connection, c: &Ctx, alvo: Value) -> Value {
        let meses = Registro::ler(&alvo).and_then(|r| r.meses(con, c, P)).unwrap();
        let recebidos: Vec<Value> = meses
            .iter()
            .flat_map(|m| recebimentos(con, m.id).unwrap())
            .map(|p| json!({"id": p.id, "data": p.data, "forma": p.forma, "valor": p.valor, "id_transacao": p.id_transacao}))
            .collect();
        let agendados: Vec<Value> = meses
            .iter()
            .filter(|m| m.saldo > 0)
            .map(|m| json!({"id": m.id, "valor": m.saldo, "vencimento": m.vencimento, "observacao": m.observacao}))
            .collect();
        let mut j = alvo;
        j["versao"] = json!(meses.iter().map(|m| m.alterado_em.clone()).max());
        j["recebidos"] = json!(recebidos);
        j["agendados"] = json!(agendados);
        j["excluidos"] = json!([]);
        j["desagendados"] = json!([]);
        j
    }

    /// A janela `j` com a baixa do agendado `id`: o que ele ainda tem continua agendado.
    fn com_baixa(mut j: Value, id: i64, lista: &[NovoPagamento]) -> Value {
        let novos = lista
            .iter()
            .map(|p| json!({"baixa_de": id, "data": p.data, "forma": p.forma, "valor": p.valor, "id_transacao": p.id_transacao}));
        j["recebidos"].as_array_mut().unwrap().extend(novos);
        let agendados = j["agendados"].as_array_mut().unwrap();
        if let Some(i) = agendados.iter().position(|a| a["id"] == id) {
            let resto = agendados[i]["valor"].as_i64().unwrap() - lista.iter().map(|p| p.valor).sum::<i64>();
            if resto > 0 {
                agendados[i]["valor"] = json!(resto);
            } else {
                agendados.remove(i);
                j["desagendados"].as_array_mut().unwrap().push(json!(id));
            }
        }
        j
    }

    /// Dá baixa num lançamento pela janela do registro dele, numa transação, e devolve os pagamentos que
    /// entraram.
    fn baixar(con: &Connection, c: &Ctx, id: i64, lista: &[NovoPagamento]) -> Res<Value> {
        let m = mes(con, c, id);
        let alvo = if m.tem_nota() { json!({"nota": m.nota_chave}) } else { json!({"lancamento": m.registro_id}) };
        let ids = || recebimentos(con, id).unwrap().into_iter().map(|p| p.id).collect::<Vec<_>>();
        let antes = ids();
        con.execute_batch("SAVEPOINT baixa").unwrap();
        let r = salvar_registro_em(con, c, P, &com_baixa(janela_de(con, c, alvo), id, lista));
        con.execute_batch(if r.is_ok() { "RELEASE baixa" } else { "ROLLBACK TO baixa; RELEASE baixa" }).unwrap();
        r?;
        Ok(json!({ "ids": ids().into_iter().filter(|i| !antes.contains(i)).collect::<Vec<_>>() }))
    }

    fn pg(data: &str, forma: &str, valor: i64) -> NovoPagamento {
        NovoPagamento {
            data: data.into(),
            forma: forma.into(),
            valor,
            id_transacao: String::new(),
            observacao: String::new(),
        }
    }

    fn ag(vencimento: &str, valor: i64) -> NovoAgendamento {
        NovoAgendamento { valor, vencimento: vencimento.into(), observacao: String::new() }
    }

    fn nota(chave: &str, valor: i64, teste: bool) -> NotaResumo {
        NotaResumo {
            chave: chave.into(),
            numero: "42".into(),
            teste,
            valor,
            tomador_nome: "Cliente Exemplo".into(),
            competencia: "2026-12".into(),
        }
    }

    fn pedido(pagamentos: Vec<NovoPagamento>, agendamentos: Vec<NovoAgendamento>, valor: i64) -> PedidoEmissao {
        PedidoEmissao {
            servico_nome: "ALUGUEL".into(),
            pagamentos,
            agendamentos,
            valor,
            tomador_nome: "Cliente Exemplo".into(),
            competencia: "2026-12".into(),
        }
    }

    fn pergunta() -> PerguntaDaNota {
        PerguntaDaNota {
            tomador: T.into(),
            tomador_nome: "Cliente Exemplo".into(),
            servico: servico(S, "ALUGUEL"),
            teste: false,
        }
    }

    /// O pedido da tela sobre o crédito do cliente `T`.
    fn do_cliente(extra: Value) -> Value {
        let mut a = json!({"tomador": T, "tomador_nome": "Cliente Exemplo"});
        for (k, v) in extra.as_object().unwrap() {
            a[k] = v.clone();
        }
        a
    }

    /// Inclui crédito para o cliente `T`, em Pix, e devolve o lançamento dele.
    fn credito(con: &Connection, c: &Ctx, valor: i64, data: &str) -> i64 {
        let a = json!({"de": livre(con, false), "valor": valor, "data": data, "forma": "pix"});
        incluir_credito_em(con, c, P, &do_cliente(a)).unwrap();
        con.query_row("SELECT MAX(id) FROM receber_conta WHERE tipo = 'credito'", [], |r| r.get(0)).unwrap()
    }

    /// O pagamento que deu origem a um crédito.
    fn pagamento_de(con: &Connection, credito: i64) -> i64 {
        con.query_row("SELECT id FROM receber_pagamento WHERE conta = ?1 AND credito = 0", [credito], |r| r.get(0)).unwrap()
    }

    /// Quanto o cliente `T` tem de crédito num ambiente.
    fn livre(con: &Connection, teste: bool) -> i64 {
        let q = PerguntaDaNota { teste, ..pergunta() };
        conta_da_nota(con, P, &q).unwrap()["credito"].as_i64().unwrap()
    }

    /// (tipo, valor, recebido, nota, situação) de cada lançamento da conta.
    fn estado(con: &Connection, c: &Ctx, conta: i64) -> Vec<(String, i64, i64, String, String)> {
        meses_da_conta(con, c, P, conta)
            .unwrap()
            .into_iter()
            .map(|m| (m.tipo, m.valor, m.recebido, m.nota_chave, m.situacao))
            .collect()
    }

    fn em(tipo: &str, valor: i64, recebido: i64, nota: &str, situacao: &str) -> (String, i64, i64, String, String) {
        (tipo.into(), valor, recebido, nota.into(), situacao.into())
    }

    /// Salva uma conta do cliente `T`.
    fn salvar_conta(con: &Connection, c: &Ctx, conta: Value) -> Res<i64> {
        let mut m = json!({"tomador": T, "tomador_nome": "Cliente Exemplo"});
        if let Some(id) = conta["id"].as_i64() {
            m["de"] = json!(conta_em(con, P, id)?.nome);
        }
        for (k, v) in conta.as_object().unwrap() {
            m[k] = v.clone();
        }
        salvar_conta_em(con, c, P, &m).map(|r| r["conta"].as_i64().unwrap())
    }

    fn conta(con: &Connection, id: i64) -> Conta {
        conta_em(con, P, id).unwrap()
    }

    fn contas(con: &Connection) -> i64 {
        con.query_row("SELECT COUNT(*) FROM receber_grupo WHERE credito = 0", [], |r| r.get(0)).unwrap()
    }

    fn linhas(con: &Connection, tabela: &str) -> i64 {
        con.query_row(&format!("SELECT COUNT(*) FROM {tabela}"), [], |r| r.get(0)).unwrap()
    }

    /// (valor, recebido, vencimento, nota, parcela/parcelas) de cada lançamento da conta.
    fn resumo(con: &Connection, c: &Ctx, conta: i64) -> Vec<(i64, i64, String, String, String)> {
        meses_da_conta(con, c, P, conta)
            .unwrap()
            .into_iter()
            .map(|m| (m.valor, m.recebido, m.vencimento, m.nota_chave, format!("{}/{}", m.parcela, m.parcelas)))
            .collect()
    }

    fn linha(valor: i64, recebido: i64, venc: &str, nota: &str, parcela: &str) -> (i64, i64, String, String, String) {
        (valor, recebido, venc.into(), nota.into(), parcela.into())
    }

    #[test]
    fn reais_formata() {
        assert_eq!(reais(0), "R$ 0,00");
        assert_eq!(reais(5), "R$ 0,05");
        assert_eq!(reais(150000), "R$ 1.500,00");
        assert_eq!(reais(123456789), "R$ 1.234.567,89");
        assert_eq!(reais(-990), "-R$ 9,90");
    }

    #[test]
    fn saldo_e_situacao() {
        let con = base();
        let c = ctx("2026-12-17");
        let id = lancar(&con, &c, 150000, "2026-12-10", 0)[0];
        assert_eq!((mes(&con, &c, id).saldo, mes(&con, &c, id).situacao.as_str()), (150000, "vencida"));
        baixar(&con, &c, id, &[pg("2026-12-15", "pix", 50000)]).unwrap();
        assert_eq!((mes(&con, &c, id).recebido, mes(&con, &c, id).saldo), (50000, 100000));
        baixar(&con, &c, id, &[pg("2026-12-16", "dinheiro", 100000)]).unwrap();
        let m = mes(&con, &c, id);
        assert_eq!((m.saldo, m.situacao.as_str()), (0, "quitada"));
        assert_eq!(m.ultimo_pagamento, "2026-12-16");
        // sem referência informada, vale o mês do vencimento
        assert_eq!(m.referencia, "2026-12");
    }

    #[test]
    fn cada_lancamento_tem_vencimento_e_atraso_proprios() {
        let con = base();
        let c = ctx("2026-12-17");
        let nov = lancar(&con, &c, 100000, "2026-11-10", 0)[0];
        let dez = lancar(&con, &c, 110000, "2026-12-10", 0)[0];
        let jan = lancar(&con, &c, 110000, "2027-01-10", 0)[0];
        assert_eq!(contas(&con), 1);
        baixar(&con, &c, nov, &[pg("2026-11-12", "pix", 100000)]).unwrap();
        let situacoes: Vec<String> =
            [nov, dez, jan].iter().map(|i| mes(&con, &c, *i).situacao).collect();
        assert_eq!(situacoes, ["quitada", "vencida", "aberta"]);
        lancar_com(&con, &c, json!({"conta": controle(&con, &c, OUTRO)})).unwrap();
        let tudo = listar(&con, &c, P).unwrap();
        let nomes: Vec<(&str, &str)> = tudo["contas"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| (x["nome"].as_str().unwrap(), x["tomador"].as_str().unwrap()))
            .collect();
        assert_eq!(nomes, [("ACORDO", T), ("ACORDO", OUTRO)]);
        let meses = tudo["meses"].as_array().unwrap();
        assert_eq!(meses.len(), 4);
        assert!(meses.iter().all(|m| m["ambiente"] == ""), "sem nota, vale nos dois ambientes");
        assert_eq!(tudo["pagamentos"][0]["mes"], nov);
        // sem dizer a conta, não entra em lugar nenhum
        let e = lancar_com(&con, &c, json!({"conta": null})).unwrap_err();
        assert_eq!(e.msg, "Escolha a conta de pagamento.");
        // a conta de um prestador não existe para outro
        let m = json!({"conta": mes(&con, &c, nov).conta, "descricao": "Multa", "valor": 5, "vencimento": "2026-12-20"});
        assert!(salvar_mes_em(&con, &c, OUTRO, &m, 0).is_err());
    }

    /// Na nota, o valor é o dela: uma baixa maior do que o agendado não entra.
    #[test]
    fn pagamento_acima_do_valor_da_nota_e_recusado_sem_gravar_nada() {
        let con = base();
        let c = ctx("2026-12-17");
        registrar_nota_em(&con, &c, P, T, S, &nota("A", 10000, false), &pedido(vec![], vec![ag("2026-12-20", 10000)], 10000))
            .unwrap();
        let id = meses_da_nota(&con, &c, P, "A").unwrap()[0].id;
        let e = baixar(&con, &c, id, &[pg("2026-12-17", "pix", 6000), pg("2026-12-17", "boleto", 5000)]).unwrap_err();
        assert!(e.msg.contains("não fecha com o valor da nota"), "{}", e.msg);
        assert_eq!((mes(&con, &c, id).saldo, linhas(&con, "receber_pagamento")), (10000, 0));
    }

    /// O lançamento feito à mão pode ter vários vencimentos e pagamentos, e vale a soma deles.
    #[test]
    fn lancamento_a_mao_vale_o_que_tem_de_recebido_e_de_agendado() {
        let con = base();
        let c = ctx("2026-12-17");
        let ids = lancar(&con, &c, 1000, "2027-01-10", 3); // três meses, cada um num registro
        let id = ids[1];
        let abrir = || janela_de(&con, &c, json!({"lancamento": id}));
        let partes = || -> Vec<(i64, i64, String, String)> {
            let meses = meses_do_lancamento(&con, &c, P, id).unwrap();
            meses.into_iter().map(|m| (m.valor, m.recebido, m.vencimento, m.referencia)).collect()
        };
        let parte = |valor: i64, recebido: i64, dia: &str| (valor, recebido, dia.to_string(), dia[..7].to_string());
        // o vencimento muda, entram mais dois e um pagamento que ninguém tinha agendado
        let mut j = abrir();
        j["agendados"][0]["vencimento"] = json!("2027-02-15");
        j["agendados"].as_array_mut().unwrap().extend([
            json!({"valor": 300, "vencimento": "2027-03-10", "observacao": "2ª parte"}),
            json!({"valor": 200, "vencimento": "2027-04-10"}),
        ]);
        j["recebidos"] = json!([{"data": "2026-12-16", "forma": "pix", "valor": 50}]);
        assert_eq!(salvar_registro_em(&con, &c, P, &j).unwrap()["mudancas"], 4);
        assert_eq!(
            partes(),
            [parte(50, 50, "2026-12-16"), parte(1000, 0, "2027-02-15"), parte(300, 0, "2027-03-10"), parte(200, 0, "2027-04-10")]
        );
        // as partes novas são do mesmo registro, com o nome e a parcela dele; os outros meses não mudam
        let meses = meses_do_lancamento(&con, &c, P, id).unwrap();
        assert!(meses.iter().all(|m| {
            (m.registro_id, m.descricao.as_str(), m.parcela, m.parcelas, m.tipo.as_str()) == (id, "Aluguel de dezembro", 2, 3, DEVEDOR)
        }));
        assert_eq!((mes(&con, &c, ids[0]).valor, mes(&con, &c, ids[2]).valor), (1000, 1000));
        let l = listar(&con, &c, P).unwrap();
        assert_eq!(l["meses"].as_array().unwrap().iter().filter(|m| m["registro_id"] == id).count(), 4);
        // sai o primeiro lançamento, o que dá o número ao registro, e o registro continua
        let mut j = abrir();
        j["agendados"].as_array_mut().unwrap().remove(0);
        j["desagendados"] = json!([id]);
        salvar_registro_em(&con, &c, P, &j).unwrap();
        assert!(mes_em(&con, &c, P, id).is_err());
        assert_eq!(partes(), [parte(50, 50, "2026-12-16"), parte(300, 0, "2027-03-10"), parte(200, 0, "2027-04-10")]);
        // o número que ficou livre não é usado de novo
        assert!(lancar(&con, &c, 5, "2026-12-20", 0)[0] > id);
        // excluído o recebido, o valor diminui, e o pagamento fica guardado como estornado
        let mut j = abrir();
        j["excluidos"] = json!([j["recebidos"][0]["id"]]);
        j["recebidos"] = json!([]);
        salvar_registro_em(&con, &c, P, &j).unwrap();
        assert_eq!(partes(), [parte(300, 0, "2027-03-10"), parte(200, 0, "2027-04-10")]);
        assert_eq!(linhas(&con, "receber_pagamento WHERE estornado = 1 AND motivo_estorno LIKE 'Exclu%'"), 1);
        // sem nada, não: para isso existe Excluir lançamento
        let mut j = abrir();
        j["desagendados"] = json!(meses_do_lancamento(&con, &c, P, id).unwrap().iter().map(|m| m.id).collect::<Vec<_>>());
        j["agendados"] = json!([]);
        assert!(salvar_registro_em(&con, &c, P, &j).unwrap_err().msg.contains("use Excluir lançamento"));
        // cancelar, reabrir e excluir pegam todas as partes, e o histórico conta uma vez só
        let todas = Alvo::Meses(meses_do_lancamento(&con, &c, P, id).unwrap().iter().map(|m| m.id).collect());
        cancelar_em(&con, &c, P, &todas, "Perdoado").unwrap();
        assert!(salvar_registro_em(&con, &c, P, &abrir()).unwrap_err().msg.contains("mudaram"), "cancelado");
        let h = historico(&con, P, &json!({"tomador": T})).unwrap();
        assert_eq!(
            (&h["linhas"][0]["acao"], &h["linhas"][0]["detalhe"], &h["linhas"][1]["acao"]),
            (&json!("Lançamento cancelado"), &json!("R$ 5,00. Motivo: Perdoado"), &json!("Pagamento excluído"))
        );
        reabrir_em(&con, &c, P, &todas).unwrap();
        excluir_em(&con, &c, P, &todas).unwrap();
        assert!(partes().is_empty());
        assert!(salvar_registro_em(&con, &c, OUTRO, &abrir()).is_err(), "de outro prestador");
    }

    #[test]
    fn serie_mensal_ajusta_o_fim_do_mes() {
        let con = base();
        let c = ctx("2026-12-17");
        let ids = lancar(&con, &c, 100000, "2027-01-31", 3);
        assert_eq!((ids.len(), contas(&con)), (3, 1));
        let meses: Vec<Mes> = ids.iter().map(|i| mes(&con, &c, *i)).collect();
        let vencs: Vec<&str> = meses.iter().map(|m| m.vencimento.as_str()).collect();
        assert_eq!(vencs, ["2027-01-31", "2027-02-28", "2027-03-31"]);
        let refs: Vec<&str> = meses.iter().map(|m| m.referencia.as_str()).collect();
        assert_eq!(refs, ["2027-01", "2027-02", "2027-03"]);
        assert_eq!((meses[1].parcela, meses[1].parcelas, meses[1].descricao.as_str()), (2, 3, "Aluguel de dezembro"));
        assert!(meses.iter().all(|x| x.serie == meses[0].serie && x.origem == "mensal"));
        // cancelar ou excluir um lançamento é só ele, mesmo no meio da série
        assert_eq!(ids_de(&cancelar_em(&con, &c, P, &Alvo::Mes(ids[1]), "Sem aula").unwrap()), [ids[1]]);
        let cancelados: Vec<bool> = ids.iter().map(|i| mes(&con, &c, *i).cancelada).collect();
        assert_eq!(cancelados, [false, true, false]);
        assert_eq!(ids_de(&excluir_em(&con, &c, P, &Alvo::Mes(ids[0])).unwrap()), [ids[0]]);
        assert!(mes_em(&con, &c, P, ids[0]).is_err());
        assert_eq!((mes(&con, &c, ids[2]).parcela, mes(&con, &c, ids[2]).parcelas), (3, 3));
        assert!(lancar_com(&con, &c, json!({"repetir": 61})).is_err());
    }

    #[test]
    fn estorno_devolve_o_saldo_e_nao_apaga() {
        let con = base();
        let c = ctx("2026-12-17");
        let id = lancar(&con, &c, 20000, "2026-12-20", 0)[0];
        let r = baixar(&con, &c, id, &[pg("2026-12-17", "pix", 20000)]).unwrap();
        let pid = ids_de(&r)[0];
        assert!(estornar_pagamento_em(&con, &c, P, pid, "").is_err()); // motivo obrigatório
        estornar_pagamento_em(&con, &c, P, pid, "Pix devolvido").unwrap();
        assert!(estornar_pagamento_em(&con, &c, P, pid, "de novo").is_err());
        assert_eq!((mes(&con, &c, id).saldo, mes(&con, &c, id).pagamentos), (20000, 1));
        // com um pagamento valendo, não se exclui; com tudo estornado, sai com os estornos
        let outro = baixar(&con, &c, id, &[pg("2026-12-17", "pix", 500)]).unwrap();
        let e = excluir_em(&con, &c, P, &Alvo::Mes(id)).unwrap_err();
        assert!(e.msg.contains("Estorne os pagamentos"), "{}", e.msg);
        estornar_pagamento_em(&con, &c, P, ids_de(&outro)[0], "Era um teste").unwrap();
        let r = excluir_em(&con, &c, P, &Alvo::Mes(id)).unwrap();
        assert_eq!((ids_de(&r), r["estornos"].as_i64()), (vec![id], Some(2)));
        // a conta continua: quem a exclui é a pessoa
        assert_eq!((linhas(&con, "receber_pagamento"), contas(&con)), (0, 1));
    }

    /// Editar nome muda só o nome, em todas as partes do registro.
    #[test]
    fn editar_nome_muda_so_o_nome_do_lancamento() {
        let con = base();
        let c = ctx("2026-12-17");
        let id = lancar(&con, &c, 20000, "2026-12-20", 0)[0];
        let mut j = janela_de(&con, &c, json!({"lancamento": id}));
        j["agendados"].as_array_mut().unwrap().push(json!({"valor": 500, "vencimento": "2027-01-20"}));
        salvar_registro_em(&con, &c, P, &j).unwrap();
        let aberta = janela_de(&con, &c, json!({"lancamento": id}));
        let renomear = |de: &str, nome: &str| renomear_em(&con, &c, P, &json!({"lancamento": id, "de": de, "nome": nome}));
        assert!(renomear("Aluguel de dezembro", " ").unwrap_err().msg.contains("nome do lançamento"));
        assert!(renomear("Aluguel", "Sala 3").unwrap_err().msg.contains("agora é Aluguel de dezembro"));
        renomear("Aluguel de dezembro", " Sala 3 ").unwrap();
        let meses = meses_do_lancamento(&con, &c, P, id).unwrap();
        let como: Vec<(&str, i64)> = meses.iter().map(|m| (m.descricao.as_str(), m.valor)).collect();
        assert_eq!(como, [("Sala 3", 20000), ("Sala 3", 500)]);
        // igual ao que estava não conta como mudança
        renomear("Sala 3", "Sala 3").unwrap();
        let h = historico(&con, P, &json!({"tomador": T})).unwrap();
        assert_eq!(h["linhas"][0]["detalhe"], "nome: de Aluguel de dezembro para Sala 3");
        assert_eq!(h["linhas"][1]["acao"], "Agendamento incluído");
        // quem estava com os pagamentos abertos salva sem perder nada, e o nome novo fica
        let mut j = aberta;
        j["agendados"][0]["valor"] = json!(100);
        salvar_registro_em(&con, &c, P, &j).unwrap();
        assert_eq!((mes(&con, &c, id).descricao.as_str(), mes(&con, &c, id).valor), ("Sala 3", 100));
        // a tela antiga, que editava por aqui, não cria um lançamento repetido
        let m = json!({"id": id, "conta": meses[0].conta, "descricao": "X", "valor": 5, "vencimento": "2026-12-20"});
        assert!(salvar_mes_em(&con, &c, P, &m, 0).unwrap_err().msg.contains("Gerenciar pagamentos"));
        assert_eq!(linhas(&con, "receber_conta"), 2);
        // cancelado, nem de outro prestador, nem uma nota
        cancelar_em(&con, &c, P, &Alvo::Meses(meses.iter().map(|m| m.id).collect()), "Engano").unwrap();
        assert!(renomear("Sala 3", "Sala 4").unwrap_err().msg.contains("cancelado"));
        assert!(renomear_em(&con, &c, OUTRO, &json!({"lancamento": id, "de": "Sala 3", "nome": "X"})).is_err());
        let r = registrar_nota_em(&con, &c, P, T, S, &nota("A", 100, false), &pedido(vec![], vec![ag("2027-01-10", 100)], 100)).unwrap();
        assert!(renomear_em(&con, &c, P, &json!({"lancamento": r["lancamentos"][0], "de": "", "nome": "X"})).is_err());
    }

    #[test]
    fn listas_da_tela_sao_conferidas() {
        let hoje = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        let ok = json!([{"data": "2026-12-17", "forma": "pix", "valor": 100}]);
        assert_eq!(ler_pagamentos(&ok, hoje).unwrap().len(), 1);
        for ruim in [
            json!([{"data": "2026-12-18", "forma": "pix", "valor": 100}]),
            json!([{"data": "2026-12-17", "forma": "bitcoin", "valor": 100}]),
            json!([{"data": "2026-12-17", "forma": "pix", "valor": 0}]),
            json!([{"data": "17/12/2026", "forma": "pix", "valor": 100}]),
            json!([{"data": "2026-12-17", "forma": "pix", "valor": 100, "id_transacao": "x".repeat(36)}]),
        ] {
            assert!(ler_pagamentos(&ruim, hoje).is_err(), "{ruim}");
        }
        let lido = ler_agendamentos(&json!([{"valor": 5, "vencimento": "2027-01-10", "observacao": " 1ª "}])).unwrap();
        assert_eq!((lido[0].vencimento.as_str(), lido[0].observacao.as_str()), ("2027-01-10", "1ª"));
        for ruim in [
            json!([{"valor": 0, "vencimento": "2027-01-10"}]),
            json!([{"valor": 5}]),
            json!([{"valor": 5, "vencimento": "10/01/2027"}]),
            json!([{"valor": 5, "vencimento": "2027-01-10", "observacao": "x".repeat(501)}]),
            json!("x"),
        ] {
            assert!(ler_agendamentos(&ruim).is_err(), "{ruim}");
        }
        assert_eq!(ler_pedido(None).unwrap(), None);
        assert_eq!(ler_pedido(Some(&Value::Null)).unwrap(), None);
        assert!(ler_pedido(Some(&json!({"pagamentos": []}))).is_err(), "sem o valor da nota");
        let p = json!({"valor": 5, "servico_nome": "Aluguel",
                       "agendamentos": [{"valor": 5, "vencimento": "2027-01-10"}]});
        let p = ler_pedido(Some(&p)).unwrap().unwrap();
        assert_eq!((p.servico_nome.as_str(), p.total()), ("ALUGUEL", 5));
    }

    #[test]
    fn a_nota_cria_a_conta_do_servico_com_o_recebido_e_os_agendamentos() {
        let con = base();
        let c = ctx("2026-12-17");
        // antes de emitir, a janela já sabe o nome da conta que vai nascer
        let r = conta_da_nota(&con, P, &pergunta()).unwrap();
        assert_eq!(r, json!({"conta": {"id": null, "nome": "ALUGUEL"}, "credito": 0}));
        assert_eq!(contas(&con), 0, "só olhar não cria nada");
        let p = pedido(vec![pg("2026-12-10", "pix", 20000), pg("2026-12-17", "dinheiro", 10000)],
            vec![ag("2027-01-10", 40000), ag("2027-02-10", 30000)],
            100000,
        );
        conferir_pedido_em(&con, P, T, false, &p).unwrap();
        let n = nota("CHAVE1", 100000, false);
        let r = registrar_nota_em(&con, &c, P, T, S, &n, &p).unwrap();
        assert_eq!((r["recebido"].as_i64(), r["agendado"].as_i64(), r["ajuste"].as_i64()), (Some(30000), Some(70000), Some(0)));
        let id = r["conta"].as_i64().unwrap();
        assert_eq!((conta(&con, id).nome.as_str(), conta(&con, id).servico.as_str()), ("ALUGUEL", S));
        let esperado = [
            linha(30000, 30000, "2026-12-17", "CHAVE1", "0/0"),
            linha(40000, 0, "2027-01-10", "CHAVE1", "0/0"),
            linha(30000, 0, "2027-02-10", "CHAVE1", "0/0"),
        ];
        assert_eq!(resumo(&con, &c, id), esperado);
        let meses = meses_da_conta(&con, &c, P, id).unwrap();
        assert!(meses.iter().all(|m| m.origem == "emissao" && m.referencia == "2026-12" && m.nota_numero == "42"));
        assert_eq!((meses[0].situacao.as_str(), meses[0].pagamentos), ("quitada", 2));
        // repetir (nova tentativa, retomada pelo protocolo) não grava de novo
        let de_novo = registrar_nota_em(&con, &c, P, T, S, &n, &p).unwrap();
        assert_eq!((&de_novo["ja_registrado"], &de_novo["conta"]), (&json!(true), &json!(id)));
        assert_eq!(resumo(&con, &c, id), esperado);
        // a nota seguinte do mesmo serviço entra na mesma conta, só com o que foi agendado
        let p = pedido(vec![], vec![ag("2027-01-20", 5000)], 5000);
        let r = registrar_nota_em(&con, &c, P, T, S, &nota("CHAVE2", 5000, false), &p).unwrap();
        assert_eq!((r["conta"].as_i64(), contas(&con)), (Some(id), 1));
        assert!(resumo(&con, &c, id).contains(&linha(5000, 0, "2027-01-20", "CHAVE2", "0/0")));
        // a de homologação também, e os lançamentos dela só contam lá
        let p = pedido(vec![pg("2026-12-17", "pix", 2000)], vec![ag("2027-01-20", 3000)], 5000);
        let r = registrar_nota_em(&con, &c, P, T, S, &nota("CHAVE3", 5000, true), &p).unwrap();
        assert_eq!((r["conta"].as_i64(), contas(&con)), (Some(id), 1));
        let meses = meses_da_conta(&con, &c, P, id).unwrap();
        assert!(meses.iter().all(|m| (m.ambiente == "2") == (m.nota_chave == "CHAVE3")));
        let de_teste: Vec<&Mes> = meses.iter().filter(|m| m.ambiente == "2").collect();
        assert_eq!((de_teste.len(), de_teste.iter().map(|m| m.recebido).sum::<i64>()), (2, 2000));
        assert!(meses.iter().filter(|m| m.ambiente != "2").all(|m| m.ambiente == "1"));
    }

    /// O lançamento feito à mão vale nos dois ambientes; o da nota, só no dela. Nada do que está na conta
    /// entra na nota.
    #[test]
    fn so_a_nota_vinculada_separa_os_ambientes() {
        let con = base();
        let c = ctx("2026-12-17");
        let a_mao = lancar(&con, &c, 100000, "2026-12-10", 0)[0];
        let antes = mes(&con, &c, a_mao);
        for (chave, teste) in [("TESTE1", true), ("CHAVE1", false)] {
            let p = pedido(vec![pg("2026-12-17", "pix", 400)], vec![ag("2027-01-05", 600)], 1000);
            let r = registrar_nota_em(&con, &c, P, T, S, &nota(chave, 1000, teste), &p).unwrap();
            let da_nota: Vec<Mes> = meses_da_nota(&con, &c, P, chave).unwrap();
            assert_eq!(da_nota.len(), 2);
            assert!(da_nota.iter().all(|m| m.ambiente == ambiente_da_nota(teste) && Some(m.conta) == r["conta"].as_i64()));
        }
        assert_eq!((mes(&con, &c, a_mao), antes.ambiente.as_str()), (antes.clone(), ""));
    }

    #[test]
    fn a_diferenca_da_nota_fica_no_ultimo_agendamento() {
        let hoje = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        let dois = [ag("2027-01-10", 600), ag("2027-02-10", 400)];
        let valores = |falta: i64| -> Vec<i64> {
            ajustar_agendamentos(&dois, falta, hoje).iter().map(|a| a.valor).collect()
        };
        assert_eq!(valores(1000), [600, 400]);
        assert_eq!(valores(1050), [600, 450]);
        assert_eq!(valores(950), [600, 350]);
        assert_eq!(valores(600), [600]);
        assert_eq!(valores(100), [100]);
        assert_eq!(valores(0), [0_i64; 0]);
        assert_eq!(valores(-50), [0_i64; 0]);
        // tudo recebido e a nota saiu maior: o que faltou fica em aberto, para hoje
        assert_eq!(ajustar_agendamentos(&[], 30, hoje), [ag("2026-12-17", 30)]);
        assert!(ajustar_agendamentos(&[], 0, hoje).is_empty());
        // nota menor que o recebido: o recebido fica como foi
        let con = base();
        let c = ctx("2026-12-17");
        let p = pedido(vec![pg("2026-12-17", "pix", 1000)], vec![], 1000);
        let r = registrar_nota_em(&con, &c, P, T, S, &nota("CHAVE1", 980, false), &p).unwrap();
        assert_eq!((r["recebido"].as_i64(), r["agendado"].as_i64(), r["ajuste"].as_i64()), (Some(1000), Some(0), Some(-20)));
        assert_eq!(resumo(&con, &c, r["conta"].as_i64().unwrap()), [linha(1000, 1000, "2026-12-17", "CHAVE1", "0/0")]);
    }

    #[test]
    fn antes_de_emitir_a_conta_precisa_fechar() {
        let con = base();
        let tudo = pedido(vec![pg("2026-12-17", "pix", 400)], vec![ag("2027-01-10", 600)], 1000);
        for teste in [false, true] {
            conferir_pedido_em(&con, P, T, teste, &tudo).unwrap();
        }
        let falta = PedidoEmissao { agendamentos: vec![], ..tudo.clone() };
        let sobra = PedidoEmissao { valor: 900, ..tudo };
        for p in [falta, sobra] {
            let e = conferir_pedido_em(&con, P, T, false, &p).unwrap_err();
            assert!(e.msg.contains("não fecha com o valor da nota"), "{}", e.msg);
        }
    }

    #[test]
    fn falha_no_meio_do_registro_nao_deixa_nada() {
        let mut con = base();
        let c = ctx("2026-12-17");
        con.execute_batch(
            "CREATE TRIGGER queda BEFORE INSERT ON receber_conta WHEN NEW.vencimento = '2027-02-10'
             BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;",
        )
        .unwrap();
        let p = pedido(vec![pg("2026-12-17", "pix", 100)],
            vec![ag("2027-01-10", 100), ag("2027-02-10", 100)],
            300,
        );
        let n = nota("CHAVE1", 300, false);
        let tx = con.transaction().unwrap();
        assert!(registrar_nota_em(&tx, &c, P, T, S, &n, &p).is_err());
        drop(tx);
        assert_eq!((contas(&con), linhas(&con, "receber_conta"), linhas(&con, "receber_pagamento")), (0, 0, 0));
        // a nova tentativa, sem a falha, grava tudo uma vez só
        con.execute_batch("DROP TRIGGER queda;").unwrap();
        registrar_nota_em(&con, &c, P, T, S, &n, &p).unwrap();
        registrar_nota_em(&con, &c, P, T, S, &n, &p).unwrap();
        assert_eq!((contas(&con), linhas(&con, "receber_conta"), linhas(&con, "receber_pagamento")), (1, 3, 1));
    }


    #[test]
    fn desativar_reativar_e_excluir_a_conta_inteira() {
        let con = base();
        let c = ctx("2026-12-18");
        let ids = lancar(&con, &c, 1000, "2026-12-05", 3);
        let id_conta = mes(&con, &c, ids[0]).conta;
        let alvo = Alvo::Conta(id_conta);
        let r = baixar(&con, &c, ids[0], &[pg("2026-12-05", "pix", 1000)]).unwrap();
        assert_eq!(ids_de(&cancelar_em(&con, &c, P, &alvo, "Contrato encerrado").unwrap()), [ids[1], ids[2]]);
        assert_eq!(mes(&con, &c, ids[0]).situacao, "quitada");
        let e = cancelar_em(&con, &c, P, &alvo, "De novo").unwrap_err();
        assert!(e.msg.contains("para desativar"), "{}", e.msg);
        assert_eq!(ids_de(&reabrir_em(&con, &c, P, &alvo).unwrap()), [ids[1], ids[2]]);
        assert!(reabrir_em(&con, &c, P, &alvo).is_err());
        // com um pagamento valendo, não se exclui; e a conta de um prestador não existe para outro
        let e = excluir_em(&con, &c, P, &alvo).unwrap_err();
        assert!(e.msg.contains("Estorne"), "{}", e.msg);
        assert!(excluir_em(&con, &c, OUTRO, &alvo).is_err());
        assert!(cancelar_em(&con, &c, OUTRO, &alvo, "De outro").is_err());
        estornar_pagamento_em(&con, &c, P, ids_de(&r)[0], "Era um teste").unwrap();
        let r = excluir_em(&con, &c, P, &alvo).unwrap();
        assert_eq!((ids_de(&r).len(), r["estornos"].as_i64()), (3, Some(1)));
        assert_eq!((contas(&con), linhas(&con, "receber_conta")), (0, 0));
        // a conta vazia também sai
        let vazia = salvar_conta(&con, &c, json!({"nome": "Vazia"})).unwrap();
        excluir_em(&con, &c, P, &Alvo::Conta(vazia)).unwrap();
        assert_eq!(contas(&con), 0);
    }

    /// A conta que a pessoa cria é de controle: tem nome próprio e nunca recebe as notas de um serviço.
    #[test]
    fn conta_de_controle_nao_se_mistura_com_a_do_servico() {
        let con = base();
        let c = ctx("2026-12-18");
        let id = salvar_conta(&con, &c, json!({"nome": " aluguel "})).unwrap();
        assert_eq!((conta(&con, id).nome.as_str(), conta(&con, id).de_servico()), ("ALUGUEL", false));
        // a do serviço de mesmo nome nasce ao lado, e a janela já diz com que nome
        assert_eq!(conta_da_nota(&con, P, &pergunta()).unwrap()["conta"], json!({"id": null, "nome": "ALUGUEL (2)"}));
        let p = pedido(vec![pg("2026-12-18", "pix", 1000)], vec![], 1000);
        for chave in ["CHAVE1", "CHAVE2"] {
            let r = registrar_nota_em(&con, &c, P, T, S, &nota(chave, 1000, false), &p).unwrap();
            assert_eq!(r["nome"], "ALUGUEL (2)");
        }
        let dela = conta_da_nota(&con, P, &pergunta()).unwrap()["conta"]["id"].as_i64().unwrap();
        assert_eq!((conta(&con, dela).servico.as_str(), conta(&con, dela).servico_nome.as_str()), (S, "ALUGUEL"));
        assert_eq!((resumo(&con, &c, id).len(), contas(&con)), (0, 2));
        // o banco recusa o mesmo serviço em duas contas
        assert!(con.execute("UPDATE receber_grupo SET servico = 'serv1' WHERE id = ?1", [id]).is_err());
        // renomear vale para as duas; o nome não se repete no cliente, e em outro cliente pode
        salvar_conta(&con, &c, json!({"id": dela, "nome": "Sala 3"})).unwrap();
        assert_eq!((conta(&con, dela).nome.as_str(), conta(&con, dela).servico.as_str()), ("SALA 3", S));
        let e = salvar_conta(&con, &c, json!({"id": id, "nome": "sala 3"})).unwrap_err();
        assert!(e.msg.contains("conta de pagamento com este nome"), "{}", e.msg);
        // a janela que abriu com o nome de antes não troca o novo
        let e = salvar_conta(&con, &c, json!({"id": dela, "de": "ALUGUEL", "nome": "Sala 4"})).unwrap_err();
        assert!(e.msg.contains("agora é SALA 3"), "{}", e.msg);
        assert!(salvar_conta(&con, &c, json!({"nome": " "})).is_err());
        assert!(salvar_conta(&con, &c, json!({"nome": "X", "tomador_nome": ""})).is_err());
        salvar_conta(&con, &c, json!({"nome": "Sala 3", "tomador": OUTRO})).unwrap();
        assert_eq!(contas(&con), 3);
        // a conta de um prestador não existe para outro
        assert!(salvar_conta_em(&con, &c, OUTRO, &json!({"id": id, "nome": "X"})).is_err());
        // na do serviço não se lança à mão, sem conta também não; e ela existe enquanto o serviço existir
        let mut m = json!({"conta": dela, "descricao": "Multa", "valor": 5, "vencimento": "2026-12-20"});
        let e = salvar_mes_em(&con, &c, P, &m, 0).unwrap_err();
        assert!(e.msg.contains("vêm das notas emitidas"), "{}", e.msg);
        m["conta"] = Value::Null;
        assert_eq!(salvar_mes_em(&con, &c, P, &m, 0).unwrap_err().msg, "Escolha a conta de pagamento.");
        let e = excluir_em(&con, &c, P, &Alvo::Conta(dela)).unwrap_err();
        assert!(e.msg.contains("serviço do cadastro"), "{}", e.msg);
        // cliente sem documento não tem cadastro: a conta do serviço é achada pelo nome
        let mut n = nota("CHAVE4", 1000, false);
        n.tomador_nome = "Consumidor".into();
        let r = registrar_nota_em(&con, &c, P, "", S, &n, &p).unwrap();
        n.chave = "CHAVE5".into();
        assert_eq!(registrar_nota_em(&con, &c, P, "", S, &n, &p).unwrap()["conta"], r["conta"]);
        let dele = conta(&con, r["conta"].as_i64().unwrap());
        assert_eq!((dele.servico.as_str(), dele.servico_nome.as_str(), dele.nome.as_str()), ("", "ALUGUEL", "ALUGUEL"));
    }

    /// O crédito não é conta: não aparece entre elas, não disputa nome e não se mexe nele como lançamento.
    #[test]
    fn credito_nao_e_conta_de_pagamento() {
        let con = base();
        let c = ctx("2026-12-22");
        let id = credito(&con, &c, 500, "2026-12-22");
        credito(&con, &c, 300, "2026-12-01");
        assert_eq!((contas(&con), livre(&con, false), livre(&con, true)), (0, 800, 800));
        let l = listar(&con, &c, P).unwrap();
        assert_eq!((l["contas"].as_array().unwrap().len(), l["meses"].as_array().unwrap().len()), (0, 2));
        let guarda = mes(&con, &c, id).conta;
        assert_eq!(
            l["creditos"],
            json!([{"id": guarda, "tomador": T, "tomador_nome": "Cliente Exemplo", "reservado": {"1": 0, "2": 0}}]),
            "uma por cliente"
        );
        // a guarda não atende por conta nenhuma
        assert!(conta_em(&con, P, guarda).is_err());
        assert!(salvar_conta(&con, &c, json!({"id": guarda, "nome": "X"})).is_err());
        assert!(cancelar_em(&con, &c, P, &Alvo::Conta(guarda), "Engano").is_err());
        assert!(excluir_em(&con, &c, P, &Alvo::Conta(guarda)).is_err());
        assert!(lancar_com(&con, &c, json!({"conta": guarda})).is_err());
        // nem as partes dela, por lançamento
        let recusas = [
            renomear_em(&con, &c, P, &json!({"lancamento": id, "de": CREDITO_DE_CLIENTE, "nome": "X"})).err(),
            baixar(&con, &c, id, &[pg("2026-12-22", "pix", 1)]).err(),
            cancelar_em(&con, &c, P, &Alvo::Mes(id), "Engano").err(),
            reabrir_em(&con, &c, P, &Alvo::Meses(vec![id])).err(),
            excluir_em(&con, &c, P, &Alvo::Mes(id)).err(),
            estornar_pagamento_em(&con, &c, P, pagamento_de(&con, id), "Engano").err(),
        ];
        for (i, e) in recusas.into_iter().enumerate() {
            assert!(e.as_ref().is_some_and(|e| e.msg == SO_EM_GERENCIAR), "{i}: {e:?}");
        }
        assert_eq!(livre(&con, false), 800);
        // a conta que a pessoa fizer com esse nome é uma conta de controle como as outras
        let feita = salvar_conta(&con, &c, json!({"nome": "Crédito de cliente"})).unwrap();
        lancar_com(&con, &c, json!({"conta": feita})).unwrap();
        // (e a ACORDO, que o apoio dos testes abre)
        assert_eq!((contas(&con), livre(&con, false)), (2, 800));
        // o crédito acompanha o cliente que muda de documento, e o do cliente excluído continua dele
        cliente_alterado_em(&con, P, T, OUTRO, Some("Empresa Exemplo")).unwrap();
        servico_excluido_em(&con, P, OUTRO, None).unwrap();
        let q = PerguntaDaNota { tomador: OUTRO.into(), ..pergunta() };
        assert_eq!(conta_da_nota(&con, P, &q).unwrap()["credito"], 800);
        assert_eq!(livre(&con, false), 0);
    }

    /// Incluir e descontar mudam um valor só, saindo sempre do mais antigo.
    #[test]
    fn credito_se_inclui_e_se_desconta() {
        let con = base();
        let c = ctx("2026-12-22");
        let descontar = |valor: i64, motivo: &str| {
            let a = json!({"de": livre(&con, false), "valor": valor, "forma": "dinheiro", "id_transacao": "R1", "motivo": motivo});
            descontar_credito_em(&con, &c, P, &do_cliente(a))
        };
        for ruim in [
            json!({"de": 0, "valor": 100, "data": "2026-12-23", "forma": "pix"}), // no futuro
            json!({"de": 0, "valor": 100, "data": "2026-12-22", "forma": "credito"}), // com crédito
            json!({"de": 0, "valor": 100, "data": "2026-12-22", "forma": BAIXA}),
            json!({"de": 0, "valor": 100, "data": "2026-12-22", "forma": AJUSTE}),
            json!({"de": 0, "valor": 0, "data": "2026-12-22", "forma": "pix"}),
            json!({"de": 0, "valor": 100, "data": "2026-12-22", "forma": "pix", "tomador_nome": ""}),
            json!({"de": 1, "valor": 100, "data": "2026-12-22", "forma": "pix"}), // a tela via outro valor
            json!({"valor": 100, "data": "2026-12-22", "forma": "pix"}), // sem dizer o que via
        ] {
            assert!(incluir_credito_em(&con, &c, P, &do_cliente(ruim.clone())).is_err(), "{ruim}");
        }
        assert!(descontar(1, "Engano").is_err(), "sem crédito nenhum");
        let antigo = credito(&con, &c, 200, "2026-12-01");
        let novo = credito(&con, &c, 300, "2026-12-20");
        let tirado = |id: i64| -> i64 {
            con.query_row("SELECT COALESCE(SUM(valor), 0) FROM receber_pagamento WHERE credito = ?1", [id], |r| r.get(0)).unwrap()
        };
        // até o total, com motivo, e só se a tela via o valor de agora; negativo não vira soma
        assert!(descontar(501, "Devolvido").unwrap_err().msg.contains("tem R$ 5,00 de crédito"));
        assert!(descontar(100, "").is_err() && descontar(0, "Devolvido").is_err() && descontar(-100, "Devolvido").is_err());
        let com = |de: i64, forma: &str| {
            let a = json!({"de": de, "valor": 200, "forma": forma, "motivo": "Devolvido"});
            descontar_credito_em(&con, &c, P, &do_cliente(a))
        };
        assert!(com(200, "pix").unwrap_err().msg.contains("agora é de R$ 5,00"));
        for forma in ["", CREDITO, BAIXA, "bitcoin"] {
            assert!(com(500, forma).unwrap_err().msg.contains("forma do desconto"), "{forma}");
        }
        assert_eq!(livre(&con, false), 500);
        assert_eq!(descontar(250, "Devolvido em mãos").unwrap()["disponivel"], 250);
        assert_eq!((tirado(antigo), tirado(novo)), (200, 50));
        assert_eq!(mes(&con, &c, novo).recebido, 300, "o que foi descontado não é recebimento");
        let guardado: (String, String, String) = con
            .query_row(
                "SELECT forma, id_transacao, observacao FROM receber_pagamento WHERE credito = ?1", [novo],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(guardado, ("dinheiro".into(), "R1".into(), "Devolvido em mãos".into()));
        // zera, e sem devolver nada ao cliente é um ajuste
        assert_eq!(com(250, AJUSTE).unwrap()["disponivel"], 50);
        assert_eq!(descontar(50, "Acerto").unwrap()["disponivel"], 0);
        assert_eq!((tirado(antigo), tirado(novo), livre(&con, true)), (200, 300, 0));
        // cada mudança fica no histórico do cliente, sem conta nenhuma
        let h = historico(&con, P, &json!({"tomador": T})).unwrap();
        let linhas = h["linhas"].as_array().unwrap();
        let acoes: Vec<&str> = linhas.iter().map(|l| l["acao"].as_str().unwrap()).collect();
        let (saiu, entrou) = ("Crédito descontado", "Crédito incluído");
        assert_eq!(acoes, [saiu, saiu, saiu, entrou, entrou]);
        assert!(linhas.iter().all(|l| l["conta"] == "" && l["alvo"] == CREDITO_DE_CLIENTE && l["quem"] == "operador"));
        assert_eq!(linhas[1]["detalhe"], "R$ 2,00 (Ajuste, 22/12/2026); ficam R$ 0,50. Motivo: Devolvido");
        assert_eq!(
            linhas[2]["detalhe"],
            "R$ 2,50 (Dinheiro, 22/12/2026, identificador R1); ficam R$ 2,50. Motivo: Devolvido em mãos"
        );
    }

    /// O crédito vale nos dois ambientes: a nota de teste não impede o desconto em produção, e pela tela
    /// de homologação não se tira o que já foi usado de verdade.
    #[test]
    fn descontar_credito_respeita_o_que_ja_foi_usado_em_producao() {
        let con = base();
        let c = ctx("2026-12-22");
        credito(&con, &c, 1000, "2026-12-01");
        let usar = |chave: &str, valor: i64, teste: bool| {
            let p = pedido(vec![pg("2026-12-22", "credito", valor)], vec![], valor);
            registrar_nota_em(&con, &c, P, T, S, &nota(chave, valor, teste), &p).unwrap();
        };
        let descontar = |valor: i64, homologacao: bool| {
            let de = livre(&con, homologacao);
            let a = json!({"de": de, "valor": valor, "forma": "pix", "motivo": "Devolvido", "homologacao": homologacao});
            descontar_credito_em(&con, &c, P, &do_cliente(a))
        };
        usar("A", 800, false);
        usar("H", 100, true);
        assert_eq!((livre(&con, false), livre(&con, true)), (200, 900));
        assert!(descontar(900, true).unwrap_err().msg.contains("até R$ 2,00"));
        descontar(50, true).unwrap();
        assert_eq!((livre(&con, false), livre(&con, true)), (150, 850));
        usar("I", 850, true);
        descontar(150, false).unwrap();
        assert_eq!((livre(&con, false), livre(&con, true)), (0, 0));
    }

    /// A base com o crédito dentro das contas (22/12/2026): ele sai de todas, sem perder nada, e uma queda
    /// no meio recomeça do zero.
    #[test]
    fn credito_sai_das_contas_de_uma_base_anterior() {
        let con = base();
        let c = ctx("2026-12-22");
        con.execute_batch(&format!(
            "ALTER TABLE receber_grupo DROP COLUMN credito;
             INSERT INTO receber_grupo (id, prestador, tomador, tomador_nome, servico, servico_nome, nome, criado_em)
                 VALUES (1, '{P}', '{T}', 'Cliente', '', '', 'CRÉDITO DE CLIENTE', '2026-12-22T08:00:00'),
                        (2, '{P}', '{T}', 'Cliente', '', '', 'ACORDO', ''),
                        (3, '{P}', '{T}', 'Cliente', 'serv1', 'ALUGUEL', 'ALUGUEL', ''),
                        (4, '{P}', '{OUTRO}', 'Outro', '', '', 'CRÉDITO DE CLIENTE', ''),
                        (5, '{P}', '', 'Consumidor', '', '', 'CRÉDITO DE CLIENTE', '');
             INSERT INTO receber_conta (id, prestador, grupo, descricao, valor, vencimento, origem, criado_em, tipo, cancelada)
                 VALUES (1, '{P}', 1, 'Sinal', 500, '2026-12-01', 'manual', '', 'credito', 0),
                        (2, '{P}', 1, 'Engano', 70, '2026-12-02', 'manual', '', 'credito', 1),
                        (3, '{P}', 2, 'Sobra', 300, '2026-12-03', 'manual', '', 'credito', 0),
                        (4, '{P}', 2, 'Multa', 90, '2026-12-04', 'manual', '', 'devedor', 0),
                        (5, '{P}', 3, 'Crédito da NFS-e nº 7', 200, '2026-12-05', 'emissao', '', 'credito', 0),
                        (6, '{P}', 4, 'Dívida', 100, '2026-12-06', 'manual', '', 'devedor', 0);
             INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, credito, criado_em)
                 VALUES (1, '{P}', '2026-12-01', 'pix', 500, 0, ''), (3, '{P}', '2026-12-03', 'pix', 300, 0, ''),
                        (5, '{P}', '2026-12-05', 'pix', 200, 0, ''), (1, '{P}', '2026-12-06', 'baixa', 100, 1, '');
             INSERT INTO receber_historico (prestador, conta, conta_nome, tomador, tomador_nome, alvo, acao, detalhe, quando, quem)
                 VALUES ('{P}', 1, 'CRÉDITO DE CLIENTE', '{T}', 'Cliente', '', 'Conta criada', '', '1', ''),
                        ('{P}', 1, 'CRÉDITO DE CLIENTE', '{T}', 'Cliente', 'Sinal', 'Crédito incluído', '', '2', ''),
                        ('{P}', 1, 'CRÉDITO DE CLIENTE', '{T}', 'Cliente', 'Engano', 'Lançamento cancelado', '', '3', ''),
                        ('{P}', 2, 'ACORDO', '{T}', 'Cliente', '', 'Conta criada', '', '4', ''),
                        ('{P}', 2, 'ACORDO', '{T}', 'Cliente', 'Sobra', 'Crédito incluído', '', '5', '');
             CREATE TRIGGER queda BEFORE DELETE ON receber_grupo BEGIN SELECT RAISE(ABORT, 'queda'); END;
             ALTER TABLE receber_conta DROP COLUMN registro;"
        ))
        .unwrap();
        assert!(tabelas_antigas(&con).unwrap());
        assert!(banco::criar_tabelas(&con).is_err());
        assert!(!tem_coluna(&con, "receber_grupo", "credito").unwrap());
        con.execute_batch("DROP TRIGGER queda;").unwrap();
        for _ in 0..2 {
            banco::criar_tabelas(&con).unwrap();
            assert!(!tabelas_antigas(&con).unwrap());
            let l = listar(&con, &c, P).unwrap();
            let nomes: Vec<(i64, &str)> = l["contas"].as_array().unwrap().iter()
                .map(|c| (c["id"].as_i64().unwrap(), c["nome"].as_str().unwrap()))
                .collect();
            // a do outro cliente tinha um saldo devedor: continua como conta de controle
            assert_eq!(nomes, [(2, "ACORDO"), (3, "ALUGUEL"), (4, "CRÉDITO DE CLIENTE")]);
            assert_eq!((livre(&con, false), livre(&con, true)), (900, 900));
            let guardas: Vec<i64> = [1, 2, 3, 5].map(|id| mes(&con, &c, id).conta).to_vec();
            assert!(guardas.iter().all(|g| *g == guardas[0] && *g > 5), "{guardas:?}");
            assert_eq!((mes(&con, &c, 4).conta, mes(&con, &c, 6).conta), (2, 4));
            assert_eq!(acoes(&con, json!({"conta": 2})), ["Conta criada"]);
            let h = historico(&con, P, &json!({"tomador": T})).unwrap();
            let linhas: Vec<(&str, &str)> = h["linhas"].as_array().unwrap().iter()
                .map(|l| (l["conta"].as_str().unwrap(), l["acao"].as_str().unwrap()))
                .collect();
            assert_eq!(
                linhas,
                [("", "Crédito incluído"), ("ACORDO", "Conta criada"), ("", "Lançamento cancelado"), ("", "Crédito incluído")]
            );
        }
    }

    /// A base de 23/12/2026, com um vencimento por lançamento feito à mão: cada um é o próprio registro, e o
    /// histórico do crédito passa a usar os nomes novos. Uma queda no meio recomeça do zero.
    #[test]
    fn base_com_um_vencimento_por_lancamento_continua_igual() {
        let con = base();
        let c = ctx("2026-12-23");
        let ids = lancar(&con, &c, 1000, "2026-12-05", 2);
        credito(&con, &c, 500, "2026-12-22");
        con.execute_batch(&format!(
            "ALTER TABLE receber_conta DROP COLUMN registro;
             INSERT INTO receber_historico (prestador, conta, conta_nome, tomador, tomador_nome, alvo, acao, detalhe, quando, quem)
                 VALUES ('{P}', 2, '', '{T}', 'Cliente', '', 'Crédito usado', 'a', '2027-1', ''),
                        ('{P}', 2, '', '{T}', 'Cliente', '', 'Crédito excluído', 'b', '2027-2', ''),
                        ('{P}', 2, '', '{T}', 'Cliente', '', 'Crédito alterado', 'de R$ 1,00 para R$ 2,00', '2027-3', '');
             CREATE TRIGGER queda BEFORE UPDATE ON receber_historico BEGIN SELECT RAISE(ABORT, 'queda'); END;"
        ))
        .unwrap();
        assert!(tabelas_antigas(&con).unwrap() && banco::criar_tabelas(&con).is_err());
        assert!(!tem_coluna(&con, "receber_conta", "registro").unwrap());
        con.execute_batch("DROP TRIGGER queda;").unwrap();
        for _ in 0..2 {
            banco::criar_tabelas(&con).unwrap();
            assert!(!tabelas_antigas(&con).unwrap());
            assert_eq!(ids.iter().map(|i| mes(&con, &c, *i).registro_id).collect::<Vec<_>>(), ids);
            assert_eq!(livre(&con, false), 500);
            assert_eq!(acoes(&con, json!({"tomador": T}))[..3], ["Crédito alterado", "Crédito descontado", "Crédito utilizado"]);
        }
        baixar(&con, &c, ids[0], &[pg("2026-12-23", "pix", 400)]).unwrap();
        assert_eq!((mes(&con, &c, ids[0]).saldo, mes(&con, &c, ids[1]).saldo), (600, 1000));
    }

    /// Todo serviço cadastrado tem a conta dele, zerada, com o nome acompanhando o cadastro.
    #[test]
    fn a_conta_acompanha_o_cadastro() {
        let con = base();
        let c = ctx("2026-12-18");
        cliente_no_cadastro(&con, T, "Cliente Exemplo", &[(S, " Aluguel ")]);
        servico_salvo_em(&con, P, T, S, " Aluguel ").unwrap();
        let id = da_conta(&con, S);
        let atual = || conta(&con, id);
        assert_eq!((atual().nome.as_str(), atual().tomador_nome.as_str()), ("ALUGUEL", "Cliente Exemplo"));
        assert_eq!(resumo(&con, &c, id).len(), 0, "nasce zerada");
        servico_salvo_em(&con, P, T, S, "Aluguel da sala").unwrap();
        assert_eq!((atual().nome.as_str(), atual().servico_nome.as_str()), ("ALUGUEL DA SALA", "ALUGUEL DA SALA"));
        // sem nome no cadastro, vale o código, como na lista de serviços
        servico_salvo_em(&con, P, T, "serv2", "").unwrap();
        assert_eq!(conta(&con, da_conta(&con, "serv2")).nome, "SERV2");
        // sem repetir o nome de outra conta do cliente
        salvar_conta(&con, &c, json!({"nome": "Loja"})).unwrap();
        servico_salvo_em(&con, P, T, S, "Loja").unwrap();
        assert_eq!((atual().nome.as_str(), atual().servico_nome.as_str()), ("LOJA (2)", "LOJA"));
        // com o nome que a pessoa deu, só o do serviço muda
        salvar_conta(&con, &c, json!({"id": id, "nome": "Contrato"})).unwrap();
        servico_salvo_em(&con, P, T, S, "Aluguel").unwrap();
        assert_eq!((atual().nome.as_str(), atual().servico_nome.as_str()), ("CONTRATO", "ALUGUEL"));
        cliente_alterado_em(&con, P, T, OUTRO, Some("Empresa Exemplo")).unwrap();
        assert_eq!((atual().tomador.as_str(), atual().tomador_nome.as_str()), (OUTRO, "Empresa Exemplo"));
        assert!(acoes(&con, json!({"tomador": OUTRO})).contains(&"Conta alterada".to_string()), "o histórico vai junto");
        assert!(acoes(&con, json!({"tomador": T})).is_empty());
        // serviço excluído com notas: a conta fica, e o próximo "serv1" não a leva
        let p = pedido(vec![], vec![ag("2027-01-10", 100)], 100);
        registrar_nota_em(&con, &c, P, OUTRO, S, &nota("A", 100, false), &p).unwrap();
        servico_excluido_em(&con, P, OUTRO, Some(S)).unwrap();
        assert_eq!((atual().servico.as_str(), atual().nome.as_str(), atual().de_servico()), ("", "CONTRATO", true));
        servico_salvo_em(&con, P, OUTRO, S, "Consultoria").unwrap();
        assert_eq!(atual().servico, "");
        // cadastrado de novo com o mesmo nome, volta para a conta dele
        servico_salvo_em(&con, P, OUTRO, "serv7", "Aluguel").unwrap();
        assert_eq!(atual().servico, "serv7");
        // sem lançamentos, a conta sai com o serviço, mesmo renomeada
        let consultoria: i64 = con
            .query_row("SELECT id FROM receber_grupo WHERE servico = ?1", [S], |r| r.get(0))
            .unwrap();
        salvar_conta(&con, &c, json!({"id": consultoria, "nome": "Minha"})).unwrap();
        servico_excluido_em(&con, P, OUTRO, Some(S)).unwrap();
        assert!(conta_em(&con, P, consultoria).is_err());
        assert!(acoes(&con, json!({"conta": consultoria})).is_empty(), "o número pode ser usado de novo");
        // cliente excluído leva as contas vazias
        servico_excluido_em(&con, P, OUTRO, None).unwrap();
        assert_eq!((contas(&con), atual().servico.as_str()), (1, ""));
    }

    /// Os serviços que já estavam no cadastro ganham conta na primeira leitura; repetir não cria de novo.
    #[test]
    fn os_servicos_do_cadastro_ganham_conta() {
        let con = base();
        let c = Ctx { quem: String::new(), ..ctx("2026-12-22") };
        cliente_no_cadastro(&con, T, "Cliente Exemplo", &[("serv1", "Aluguel"), ("serv2", ""), ("serv10", "Aluguel")]);
        cliente_no_cadastro(&con, OUTRO, "", &[("serv1", "Aluguel")]);
        con.execute("INSERT INTO arquivo (nome) VALUES (?1)", [format!("pessoas/prestador/{P}/tomador/{T}/notas.ini")]).unwrap();
        salvar_conta(&con, &c, json!({"nome": "Multa"})).unwrap();
        assert_eq!(completar_contas_em(&con, &c, P).unwrap(), 4);
        assert_eq!(completar_contas_em(&con, &c, P).unwrap(), 0);
        let mut nomes: Vec<(String, String, String)> = con
            .prepare("SELECT servico, nome, tomador_nome FROM receber_grupo WHERE servico <> ''")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        nomes.sort();
        let l = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        let sem_nome = crate::texto::format_documento(OUTRO);
        let mut esperado = [
            l("serv1", "ALUGUEL", "Cliente Exemplo"), l("serv10", "ALUGUEL (2)", "Cliente Exemplo"),
            l("serv2", "SERV2", "Cliente Exemplo"), l("serv1", "ALUGUEL", &sem_nome),
        ];
        esperado.sort();
        assert_eq!(nomes, esperado);
        let tudo = listar(&con, &c, P).unwrap();
        assert_eq!((tudo["contas"].as_array().unwrap().len(), tudo["meses"].as_array().unwrap().len()), (5, 0));
        assert_eq!(completar_contas_em(&con, &c, OUTRO).unwrap(), 0, "outro prestador não tem serviços");
    }

    // ---- editar o registro da nota -------------------------------------------------------------- //

    /// O registro da nota "A" como a janela Gerenciar pagamentos o abre.
    fn janela(con: &Connection, c: &Ctx) -> Value {
        janela_de(con, c, json!({"nota": "A"}))
    }

    /// (forma, valor, data) dos recebidos e (valor, vencimento) dos agendados da nota "A".
    fn partes(con: &Connection, c: &Ctx) -> (Vec<(String, i64, String)>, Vec<(i64, String)>) {
        let v = janela(con, c);
        let t = |v: &Value, campo: &str| v[campo].as_str().unwrap().to_string();
        (
            v["recebidos"].as_array().unwrap().iter().map(|p| (t(p, "forma"), p["valor"].as_i64().unwrap(), t(p, "data"))).collect(),
            v["agendados"].as_array().unwrap().iter().map(|a| (a["valor"].as_i64().unwrap(), t(a, "vencimento"))).collect(),
        )
    }

    /// Nota "A" de 1.000: 400 em Pix recebidos, 300 para janeiro e 300 para fevereiro.
    fn nota_editavel(con: &Connection, c: &Ctx) {
        let p = pedido(
            vec![pg("2026-12-10", "pix", 400)], vec![ag("2027-01-10", 300), ag("2027-02-10", 300)], 1000,
        );
        registrar_nota_em(con, c, P, T, S, &nota("A", 1000, false), &p).unwrap();
    }

    #[test]
    fn editar_a_nota_muda_recebidos_e_agendados_de_uma_vez() {
        let con = base();
        let c = ctx("2026-12-17");
        nota_editavel(&con, &c);
        let rec = |f: &str, v: i64, d: &str| (f.to_string(), v, d.to_string());
        let age = |v: i64, d: &str| (v, d.to_string());
        // salvar sem mexer em nada não muda nem anota nada
        let antes = (partes(&con, &c), linhas(&con, "receber_historico"));
        assert_eq!(salvar_registro_em(&con, &c, P, &janela(&con, &c)).unwrap()["mudancas"], 0);
        assert_eq!((partes(&con, &c), linhas(&con, "receber_historico")), antes);
        // forma, data, valor e identificador do recebido; reagendar; e o que diminuiu vai para outro
        let mut j = janela(&con, &c);
        j["recebidos"][0] = json!({"id": j["recebidos"][0]["id"], "data": "2026-12-11", "forma": "dinheiro", "valor": 350, "id_transacao": "E1"});
        j["agendados"][0]["vencimento"] = json!("2027-01-20");
        j["agendados"][0]["observacao"] = json!("1ª parcela");
        j["agendados"].as_array_mut().unwrap().push(json!({"valor": 50, "vencimento": "2027-03-10"}));
        assert_eq!(salvar_registro_em(&con, &c, P, &j).unwrap()["mudancas"], 3);
        assert_eq!(
            partes(&con, &c),
            (vec![rec("dinheiro", 350, "2026-12-11")], vec![age(300, "2027-01-20"), age(300, "2027-02-10"), age(50, "2027-03-10")])
        );
        // baixa parcial de janeiro (o resto continua agendado), baixa inteira de fevereiro, março sai e
        // entra um recebimento à parte
        let mut j = janela(&con, &c);
        let (jan, fev, mar) = (&j["agendados"][0]["id"], &j["agendados"][1]["id"], &j["agendados"][2]["id"]);
        let novos = [
            json!({"baixa_de": jan, "data": "2026-12-17", "forma": "pix", "valor": 100}),
            json!({"baixa_de": fev, "data": "2026-12-17", "forma": "boleto", "valor": 300}),
            json!({"data": "2026-12-16", "forma": "cheque", "valor": 50}),
        ];
        let (resto, sai) = (json!([{"id": jan, "valor": 200, "vencimento": "2027-01-20", "observacao": "1ª parcela"}]), json!([fev, mar]));
        j["recebidos"].as_array_mut().unwrap().extend(novos);
        j["agendados"] = resto;
        j["desagendados"] = sai;
        salvar_registro_em(&con, &c, P, &j).unwrap();
        let (mut recebidos, agendados) = partes(&con, &c);
        recebidos.sort();
        assert_eq!(
            (recebidos, agendados),
            (
                vec![rec("boleto", 300, "2026-12-17"), rec("cheque", 50, "2026-12-16"), rec("dinheiro", 350, "2026-12-11"), rec("pix", 100, "2026-12-17")],
                vec![age(200, "2027-01-20")]
            )
        );
        let meses = meses_da_nota(&con, &c, P, "A").unwrap();
        assert_eq!(meses.iter().map(|m| m.valor).sum::<i64>(), 1000, "a soma continua a ser a nota");
        assert!(meses.iter().all(|m| m.nota_numero == "42" && m.referencia == "2026-12" && m.ambiente == "1"));
        let com_nota: i64 = con
            .query_row("SELECT COUNT(*) FROM receber_pagamento WHERE nota_chave = 'A' AND nota_numero = '42'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(com_nota, 4);
        // excluir recebidos: ficam guardados como estornados, e o valor volta a ser agendado
        let mut j = janela(&con, &c);
        let sai = json!(j["recebidos"].as_array().unwrap().iter().map(|p| p["id"].clone()).collect::<Vec<_>>());
        j["excluidos"] = sai;
        j["recebidos"] = json!([]);
        j["agendados"][0]["valor"] = json!(1000);
        salvar_registro_em(&con, &c, P, &j).unwrap();
        assert_eq!(partes(&con, &c), (vec![], vec![age(1000, "2027-01-20")]));
        assert_eq!((linhas(&con, "receber_conta"), linhas(&con, "receber_pagamento")), (1, 4));
        // baixa de tudo, em duas vezes: a parcial mantém o resto agendado
        let id = meses_da_nota(&con, &c, P, "A").unwrap()[0].id;
        baixar(&con, &c, id, &[pg("2026-12-17", "pix", 999)]).unwrap();
        assert_eq!(partes(&con, &c).1, [age(1, "2027-01-20")]);
        baixar(&con, &c, id, &[pg("2026-12-17", "pix", 1)]).unwrap();
        assert_eq!(mes(&con, &c, id).situacao, "quitada");
    }

    /// O pagamento com crédito que muda devolve o que tinha usado antes de usar de novo.
    #[test]
    fn editar_pagamento_com_credito() {
        let con = base();
        let c = ctx("2026-12-17");
        credito(&con, &c, 600, "2026-12-01");
        nota_editavel(&con, &c);
        let trocar = |forma: &str, valor: i64, resto: i64| {
            let mut j = janela(&con, &c);
            for (campo, v) in [("forma", json!(forma)), ("valor", json!(valor))] {
                j["recebidos"][0][campo] = v;
            }
            j["agendados"][0]["valor"] = json!(resto);
            salvar_registro_em(&con, &c, P, &j)
        };
        trocar("credito", 400, 300).unwrap(); // Pix vira crédito
        assert_eq!(livre(&con, false), 200);
        trocar("credito", 600, 100).unwrap(); // o crédito que ele já usava conta
        assert_eq!(livre(&con, false), 0);
        assert!(trocar("credito", 601, 99).unwrap_err().msg.contains("crédito de cliente disponível é de R$ 6,00"));
    }

    #[test]
    fn a_edicao_que_nao_confere_e_recusada() {
        let mut con = base();
        let c = ctx("2026-12-17");
        nota_editavel(&con, &c);
        let certa = janela(&con, &c);
        let antes = partes(&con, &c);
        let mudar = |f: &dyn Fn(&mut Value)| {
            let mut j = certa.clone();
            f(&mut j);
            j
        };
        let casos: [(&str, Value); 10] = [
            ("não fecha", mudar(&|j| j["agendados"][0]["valor"] = json!(299))),
            ("mudaram", mudar(&|j| j["recebidos"] = json!([]))), // sumiu sem dizer que era para excluir
            ("mudaram", mudar(&|j| j["agendados"].as_array_mut().unwrap().truncate(1))),
            ("mudaram", mudar(&|j| j["recebidos"][0]["id"] = json!(999))),
            ("mudaram", mudar(&|j| j["agendados"][1]["id"] = j["agendados"][0]["id"].clone())), // repetido
            ("mudaram", mudar(&|j| j["recebidos"][0]["baixa_de"] = json!(999))),
            ("mudaram", mudar(&|j| j["nota"] = json!("OUTRA"))),
            ("mudaram", mudar(&|j| j["versao"] = json!("2026-12-01T08:00:00"))), // outra pessoa salvou no meio
            ("posterior a hoje", mudar(&|j| j["recebidos"][0]["data"] = json!("2026-12-18"))),
            ("Agendamento nº 1", mudar(&|j| j["agendados"][0]["vencimento"] = json!(""))),
        ];
        for (motivo, j) in casos {
            let e = salvar_registro_em(&con, &c, P, &j).unwrap_err();
            assert!(e.msg.contains(motivo), "{motivo}: {}", e.msg);
            assert_eq!(partes(&con, &c), antes, "{motivo}");
        }
        assert!(salvar_registro_em(&con, &c, OUTRO, &certa).is_err(), "nota de outro prestador");
        // alguém deu baixa com a janela aberta
        let jan = certa["agendados"][0]["id"].as_i64().unwrap();
        let tx = con.transaction().unwrap();
        baixar(&tx, &c, jan, &[pg("2026-12-17", "pix", 300)]).unwrap();
        assert!(salvar_registro_em(&tx, &c, P, &certa).unwrap_err().msg.contains("mudaram"));
        drop(tx);
        // uma queda em qualquer gravação volta tudo, inclusive o histórico
        let tudo = mudar(&|j| {
            let (jan, fev) = (j["agendados"][0]["id"].clone(), j["agendados"][1]["id"].clone());
            j["excluidos"] = json!([j["recebidos"][0]["id"]]);
            j["recebidos"] = json!([{"baixa_de": jan, "data": "2026-12-17", "forma": "pix", "valor": 100}]);
            j["agendados"] = json!([{"id": jan, "valor": 800, "vencimento": "2027-01-11"}, {"valor": 100, "vencimento": "2027-05-10"}]);
            j["desagendados"] = json!([fev]);
        });
        let antes = (partes(&con, &c), linhas(&con, "receber_historico"));
        for queda in [
            "UPDATE OF estornado ON receber_pagamento", "UPDATE OF valor ON receber_conta", "INSERT ON receber_pagamento",
            "INSERT ON receber_conta", "UPDATE OF conta ON receber_pagamento", "DELETE ON receber_conta",
            "INSERT ON receber_historico WHEN NEW.acao = 'Agendamento incluído'",
        ] {
            con.execute_batch(&format!("CREATE TRIGGER queda BEFORE {queda} BEGIN SELECT RAISE(ABORT, 'queda'); END;")).unwrap();
            let tx = con.transaction().unwrap();
            assert!(salvar_registro_em(&tx, &c, P, &tudo).is_err(), "{queda}");
            drop(tx);
            con.execute_batch("DROP TRIGGER queda;").unwrap();
            assert_eq!((partes(&con, &c), linhas(&con, "receber_historico")), antes, "{queda}");
        }
        salvar_registro_em(&con, &c, P, &tudo).unwrap();
        // em PENDÊNCIAS, não se edita
        let mudanca = Mudanca::Pendente { nota: "A".into(), motivo: "cancelada", em: String::new() };
        aplicar_mudanca(&con, &c, P, &mudanca).unwrap();
        assert!(salvar_registro_em(&con, &c, P, &janela(&con, &c)).unwrap_err().msg.contains("PENDÊNCIAS"));
    }

    /// O histórico conta quem fez o quê, na conta e no cliente, e sobrevive ao que foi excluído.
    #[test]
    fn historico_conta_tudo_o_que_foi_feito() {
        let con = base();
        let c = ctx("2026-12-17");
        nota_editavel(&con, &c);
        let id = conta_da_nota(&con, P, &pergunta()).unwrap()["conta"]["id"].as_i64().unwrap();
        assert_eq!(
            acoes(&con, json!({"conta": id})),
            ["Agendamento incluído", "Agendamento incluído", "Pagamento recebido", "Nota vinculada", "Conta criada"]
        );
        let ela = Ctx { quem: "maria".into(), agora: "2026-12-18T09:00:00".into(), ..ctx("2026-12-18") };
        let mut j = janela(&con, &c);
        j["agendados"][0]["vencimento"] = json!("2027-01-20");
        j["recebidos"][0]["forma"] = json!("dinheiro");
        salvar_registro_em(&con, &ela, P, &j).unwrap();
        let jan = j["agendados"][0]["id"].as_i64().unwrap();
        baixar(&con, &ela, jan, &[pg("2026-12-18", "pix", 100)]).unwrap();
        let h = historico(&con, P, &json!({"conta": id})).unwrap();
        assert_eq!(h["mais"], false);
        let linha = |i: usize, campo: &str| h["linhas"][i][campo].as_str().unwrap().to_string();
        assert_eq!(
            (linha(0, "quem"), linha(0, "quando"), linha(0, "alvo"), linha(0, "acao")),
            ("maria".into(), "2026-12-18T09:00:00".into(), "NFS-e nº 42".into(), "Baixa".into())
        );
        assert_eq!(linha(0, "detalhe"), "R$ 1,00 (Pix, 18/12/2026) do vencimento 20/01/2027; continuam agendados R$ 2,00");
        assert_eq!(linha(1, "detalhe"), "R$ 3,00 para 10/01/2027: vencimento: de 10/01/2027 para 20/01/2027");
        assert_eq!(linha(2, "detalhe"), "R$ 4,00 (Pix, 10/12/2026): forma: de Pix para Dinheiro");
        // conta excluída: some da conta, continua no cliente
        let multa = lancar(&con, &c, 100, "2026-12-20", 0)[0];
        let acordo = mes(&con, &c, multa).conta;
        cancelar_em(&con, &c, P, &Alvo::Mes(multa), "Perdoada").unwrap();
        excluir_em(&con, &c, P, &Alvo::Conta(acordo)).unwrap();
        assert!(acoes(&con, json!({"conta": acordo})).is_empty());
        let do_cliente = acoes(&con, json!({"tomador": T}));
        for acao in ["Conta excluída", "Lançamento excluído", "Lançamento cancelado", "Lançamento incluído", "Baixa"] {
            assert!(do_cliente.contains(&acao.to_string()), "{acao}");
        }
        assert!(historico(&con, P, &json!({})).is_err(), "sem dizer de quem");
        assert!(acoes(&con, json!({"tomador": OUTRO})).is_empty());
        assert_eq!(historico(&con, OUTRO, &json!({"conta": id})).unwrap()["linhas"], json!([]));
    }

    // ---- bases anteriores --------------------------------------------------------------------- //

    /// A base de 22/12 sem histórico: as contas com nota e as feitas com o nome de um serviço do cadastro são
    /// de serviço, e o histórico começa com o que está guardado.
    #[test]
    fn base_sem_historico_ganha_o_do_que_ja_existia() {
        let con = base();
        let c = ctx("2026-12-22");
        cliente_no_cadastro(&con, T, "Cliente", &[("serv1", "Aluguel")]);
        con.execute_batch(&format!(
            "INSERT INTO receber_grupo (id, prestador, tomador, tomador_nome, nome, criado_em, criado_por)
                 VALUES (1, '{P}', '{T}', 'Cliente', 'ALUGUEL', '2026-12-01T08:00:00', 'ana'),
                        (2, '{P}', '', 'Consumidor', 'REFORMA', '2026-12-02T08:00:00', 'ana'),
                        (3, '{P}', '{T}', 'Cliente', 'MULTA', '2026-12-03T08:00:00', 'ana');
             INSERT INTO receber_conta (id, prestador, grupo, descricao, referencia, valor, vencimento, origem,
                     nota_chave, nota_numero, cancelada, motivo_cancelamento, criado_em, criado_por, alterado_em)
                 VALUES (1, '{P}', 2, '', '2026-12', 100, '2026-12-10', 'emissao', 'A', '7', 0, '', '2026-12-04T08:00:00', 'ana', ''),
                        (2, '{P}', 3, 'Atraso', '2026-12', 50, '2026-12-11', 'manual', '', '', 1, 'Perdoada', '2026-12-05T08:00:00', 'ana', '2026-12-06T08:00:00');
             INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, nota_chave, estornado, estornado_em,
                     estornado_por, motivo_estorno, criado_em, criado_por)
                 VALUES (1, '{P}', '2026-12-10', 'pix', 100, 'A', 1, '2026-12-08T08:00:00', 'bia', 'Devolvido', '2026-12-07T08:00:00', 'ana');
             DROP TABLE receber_historico;"
        ))
        .unwrap();
        for _ in 0..2 {
            assert!(tabelas_antigas(&con).unwrap() || linhas(&con, "receber_historico") == 8);
            banco::criar_tabelas(&con).unwrap();
            let de = |id: i64| (conta(&con, id).servico, conta(&con, id).servico_nome);
            assert_eq!(de(1), (S.into(), "ALUGUEL".into()));
            assert_eq!(de(2), ("".into(), "REFORMA".into()));
            assert_eq!(de(3), ("".into(), "".into()));
            assert_eq!(acoes(&con, json!({"conta": 2})), ["Pagamento estornado", "Pagamento recebido", "Lançamento incluído", "Conta criada"]);
            assert_eq!(acoes(&con, json!({"conta": 3})), ["Lançamento cancelado", "Lançamento incluído", "Conta criada"]);
            let h = historico(&con, P, &json!({"conta": 3})).unwrap();
            assert_eq!(h["linhas"][0]["quem"], "usuário não registrado");
            assert_eq!(completar_contas_em(&con, &c, P).unwrap(), 0);
        }
        let h = historico(&con, P, &json!({"tomador": "", "tomador_nome": "Consumidor"})).unwrap();
        assert_eq!((&h["linhas"][0]["quem"], &h["linhas"][0]["alvo"]), (&json!("bia"), &json!("NFS-e nº 7")));
        assert_eq!(h["linhas"][0]["detalhe"], "R$ 1,00 (Pix, 10/12/2026). Motivo: Devolvido");
    }

    /// Volta o ambiente a cada lançamento e pagamento, como na manhã de 22/12/2026.
    fn ambiente_no_lancamento(con: &Connection) {
        sem_credito_nem_pendencia(con);
        con.execute_batch(
            "ALTER TABLE receber_conta DROP COLUMN ambiente;
             ALTER TABLE receber_conta ADD COLUMN teste INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE receber_pagamento ADD COLUMN teste INTEGER NOT NULL DEFAULT 0;",
        )
        .unwrap();
    }

    /// Tira o que chegou na noite de 22/12/2026: pendências, tipo do lançamento e crédito de cliente.
    fn sem_credito_nem_pendencia(con: &Connection) {
        con.execute_batch(
            "DROP TABLE receber_historico;
             ALTER TABLE receber_grupo DROP COLUMN credito;
             DROP INDEX receber_pagamento_credito;
             ALTER TABLE receber_pagamento DROP COLUMN credito;
             ALTER TABLE receber_conta DROP COLUMN tipo;
             ALTER TABLE receber_conta DROP COLUMN pendencia;
             ALTER TABLE receber_conta DROP COLUMN pendencia_em;",
        )
        .unwrap();
    }

    /// Volta a separar as contas por ambiente, como até 22/12/2026.
    fn separadas_por_ambiente(con: &Connection) {
        ambiente_no_lancamento(con);
        con.execute_batch(
            "DROP INDEX receber_grupo_do_servico;
             ALTER TABLE receber_grupo ADD COLUMN teste INTEGER NOT NULL DEFAULT 0;
             CREATE UNIQUE INDEX receber_grupo_servico
                 ON receber_grupo (prestador, tomador, servico, teste) WHERE servico <> '';",
        )
        .unwrap();
    }

    /// Volta as tabelas de contas ao formato de 21/12/2026 (ou, sem `com_conta`, ao de 19/12).
    fn formato_antigo(con: &Connection, com_conta: bool) {
        separadas_por_ambiente(con);
        con.execute_batch("ALTER TABLE receber_grupo DROP COLUMN servico_nome;").unwrap();
        con.execute_batch(
            "DROP INDEX receber_conta_da_nota;
             CREATE UNIQUE INDEX receber_conta_nota
                 ON receber_conta (prestador, nota_chave) WHERE nota_chave <> '';",
        )
        .unwrap();
        if com_conta {
            con.execute_batch(
                "ALTER TABLE receber_grupo ADD COLUMN pagamento INTEGER NOT NULL DEFAULT 0;
                 CREATE INDEX receber_grupo_pagamento ON receber_grupo (pagamento);
                 CREATE TABLE receber_conta_pagamento (
                     id INTEGER PRIMARY KEY, prestador TEXT NOT NULL, tomador TEXT NOT NULL DEFAULT '',
                     tomador_nome TEXT NOT NULL DEFAULT '', nome TEXT NOT NULL, teste INTEGER NOT NULL DEFAULT 0,
                     criado_em TEXT NOT NULL, criado_por TEXT NOT NULL DEFAULT '');
                 CREATE INDEX receber_conta_pagamento_cliente ON receber_conta_pagamento (prestador, tomador);",
            )
            .unwrap();
        }
    }

    /// As contas de pagamento de 21/12 (que reuniam serviços) viram uma por serviço, sem perder nenhum
    /// lançamento; abrir de novo não muda nada.
    #[test]
    fn contas_com_varios_servicos_sao_separadas() {
        let con = base();
        let c = ctx("2026-12-22");
        formato_antigo(&con, true);
        let antiga = |tomador: &str, nome: &str, teste: i64| {
            con.execute(
                "INSERT INTO receber_conta_pagamento (prestador, tomador, tomador_nome, nome, teste, criado_em)
                 VALUES (?1, ?2, 'Cliente Ação', ?3, ?4, '2026-12-19T08:00:00')",
                params![P, tomador, nome, teste],
            )
            .unwrap();
            con.last_insert_rowid()
        };
        let grupo = |conta: i64, tomador: &str, servico: &str, nome: &str, teste: i64| {
            con.execute(
                "INSERT INTO receber_grupo (prestador, tomador, tomador_nome, servico, nome, teste, pagamento, criado_em)
                 VALUES (?1, ?2, 'Cliente Ação', ?3, ?4, ?5, ?6, '2026-12-19T08:00:00')",
                params![P, tomador, servico, nome, teste, conta],
            )
            .unwrap();
            let id = con.last_insert_rowid();
            con.execute(
                "INSERT INTO receber_conta (prestador, grupo, descricao, referencia, valor, vencimento, origem,
                     nota_chave, criado_em)
                 VALUES (?1, ?2, '', '2026-12', 100, '2026-12-10', 'manual', ?3, '')",
                params![P, id, format!("N{id}")],
            )
            .unwrap();
            id
        };
        let teste = antiga(T, "TESTE", 0);
        let obra = grupo(teste, T, "s1", "ALUGUEL DA SALA", 0); // sozinho numa conta com nome: fica o da conta
        let automatica = antiga(T, "CLIENTE AÇÃO", 0);
        let a = grupo(automatica, T, "s2", "ALUGUEL", 0);
        let b = grupo(automatica, T, "s3", "TESTE", 0); // já existe uma TESTE
        let avulso = grupo(automatica, T, "", "SEM SERVIÇO", 0);
        let vazia = antiga(T, "VAZIA", 0);
        let homologacao = antiga(T, "CLIENTE AÇÃO", 1);
        let h = grupo(homologacao, T, "s1", "ALUGUEL DA SALA", 1); // o mesmo serviço: vai para a de produção
        assert!(vazia > 0 && tabelas_antigas(&con).unwrap());
        for _ in 0..2 {
            banco::criar_tabelas(&con).unwrap();
            let nome = |id: i64| (conta(&con, id).nome, conta(&con, id).servico_nome);
            assert_eq!(nome(obra), ("TESTE".into(), "ALUGUEL DA SALA".into()));
            assert_eq!(nome(a), ("ALUGUEL".into(), "ALUGUEL".into()));
            assert_eq!(nome(b), ("TESTE (2)".into(), "TESTE".into()));
            assert_eq!(nome(avulso), ("CLIENTE AÇÃO".into(), "CLIENTE AÇÃO".into()), "tem nota: é de serviço");
            assert!(conta_em(&con, P, h).is_err());
            assert_eq!(contas(&con), 5, "a vazia continua");
            assert_eq!(linhas(&con, "receber_conta"), 5);
            assert!([a, b, avulso].iter().all(|id| resumo(&con, &c, *id).len() == 1));
            let da_obra: Vec<String> =
                meses_da_conta(&con, &c, P, obra).unwrap().into_iter().map(|m| m.ambiente).collect();
            assert_eq!(da_obra, ["1", "2"]);
            assert!(!tem_coluna(&con, "receber_grupo", "pagamento").unwrap());
            assert!(!tabelas_antigas(&con).unwrap());
        }
        let vazia = contas_do_cliente(&con, P, &Cliente { documento: T, nome: "" }).unwrap();
        assert!(vazia.iter().any(|x| x.nome == "VAZIA" && x.servico.is_empty() && x.criado_em == "2026-12-19T08:00:00"));
        // e o índice novo aceita os vários lançamentos de uma nota
        let p = pedido(vec![], vec![ag("2027-01-10", 50), ag("2027-02-10", 50)], 100);
        registrar_nota_em(&con, &c, P, T, "s2", &nota("NOVA", 100, false), &p).unwrap();
    }

    /// Uma queda no meio da mudança não deixa a base pela metade: volta tudo e recomeça depois.
    #[test]
    fn queda_no_meio_da_mudanca_volta_tudo() {
        let con = base();
        formato_antigo(&con, true);
        con.execute_batch(&format!(
            "INSERT INTO receber_conta_pagamento (id, prestador, tomador, tomador_nome, nome, criado_em)
                 VALUES (1, '{P}', '{T}', 'Cliente', 'OBRA', ''), (2, '{P}', '{T}', 'Cliente', 'VAZIA', '');
             INSERT INTO receber_grupo (id, prestador, tomador, tomador_nome, servico, nome, pagamento, criado_em)
                 VALUES (7, '{P}', '{T}', 'Cliente', 's1', 'ALUGUEL', 1, '');
             CREATE TRIGGER queda BEFORE INSERT ON receber_grupo BEGIN SELECT RAISE(ABORT, 'queda'); END;"
        ))
        .unwrap();
        assert!(banco::criar_tabelas(&con).is_err());
        assert!(tem_coluna(&con, "receber_grupo", "pagamento").unwrap());
        assert!(!tem_coluna(&con, "receber_grupo", "servico_nome").unwrap());
        assert_eq!(linhas(&con, "receber_conta_pagamento"), 2);
        let nome: String = con.query_row("SELECT nome FROM receber_grupo WHERE id = 7", [], |r| r.get(0)).unwrap();
        assert_eq!(nome, "ALUGUEL");
        con.execute_batch("DROP TRIGGER queda;").unwrap();
        banco::criar_tabelas(&con).unwrap();
        assert_eq!((conta(&con, 7).nome.as_str(), contas(&con)), ("OBRA", 2));
    }

    /// Base de 19/12: um grupo por serviço, sem conta de pagamento.
    #[test]
    fn contas_por_servico_antigas_ficam_como_estao() {
        let con = base();
        formato_antigo(&con, false);
        let antiga = |tomador: &str, servico: &str, nome: &str, teste: i64| {
            con.execute(
                "INSERT INTO receber_grupo (prestador, tomador, tomador_nome, servico, nome, teste, criado_em)
                 VALUES (?1, ?2, 'Cliente Ação', ?3, ?4, ?5, '2026-12-01T08:00:00')",
                params![P, tomador, servico, nome, teste],
            )
            .unwrap();
            con.last_insert_rowid()
        };
        let a = antiga(T, S, "Aluguel", 0);
        let b = antiga(T, "", "Consultoria ção", 0);
        let h = antiga(T, S, "Aluguel", 1);
        for _ in 0..2 {
            banco::criar_tabelas(&con).unwrap();
            assert_eq!(contas(&con), 2, "a de homologação foi para a do mesmo serviço");
            assert_eq!((conta(&con, a).nome.as_str(), conta(&con, a).servico_nome.as_str()), ("ALUGUEL", "ALUGUEL"));
            assert_eq!((conta(&con, b).nome.as_str(), conta(&con, b).servico_nome.as_str()), ("CONSULTORIA ÇÃO", ""));
            assert!(conta_em(&con, P, h).is_err());
        }
    }

    /// Bases que separavam homologação de produção: uma conta só por serviço (ou por nome, sem serviço),
    /// com o nome da de produção; os lançamentos, sem nota, valem nos dois. Nada se perde.
    #[test]
    fn contas_separadas_por_ambiente_viram_uma_so() {
        let con = base();
        let c = ctx("2026-12-22");
        separadas_por_ambiente(&con);
        let antiga = |tomador: &str, servico: &str, nome: &str, teste: i64| {
            con.execute(
                "INSERT INTO receber_grupo (prestador, tomador, tomador_nome, servico, servico_nome, nome, teste, criado_em)
                 VALUES (?1, ?2, 'Cliente', ?3, ?3, ?4, ?5, '')",
                params![P, tomador, servico, nome, teste],
            )
            .unwrap();
            let id = con.last_insert_rowid();
            con.execute(
                "INSERT INTO receber_conta (prestador, grupo, descricao, referencia, valor, vencimento, origem, criado_em)
                 VALUES (?1, ?2, '', '2026-12', 100, '2026-12-10', 'manual', '')",
                params![P, id],
            )
            .unwrap();
            let mes = con.last_insert_rowid();
            con.execute(
                "INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, teste, criado_em)
                 VALUES (?1, ?2, '2026-12-10', 'pix', 40, ?3, '')",
                params![mes, P, teste],
            )
            .unwrap();
            id
        };
        let h1 = antiga(T, "s1", "ALUGUEL", 1); // criada antes da de produção, mas é ela que sai
        let p1 = antiga(T, "s1", "SALA DO CENTRO", 0);
        let p2 = antiga(T, "", "ACORDO", 0);
        let h2 = antiga(T, "", "ACORDO", 1);
        let h3 = antiga(T, "s2", "SALA DO CENTRO", 1); // só de homologação, com nome já usado
        let outro = antiga(OUTRO, "s1", "ALUGUEL", 1); // outro cliente não se mistura
        // uma queda no meio volta tudo
        con.execute_batch("CREATE TRIGGER queda BEFORE DELETE ON receber_grupo WHEN old.nome = 'ACORDO'
                           BEGIN SELECT RAISE(ABORT, 'queda'); END;").unwrap();
        assert!(banco::criar_tabelas(&con).is_err());
        assert_eq!(linhas(&con, "receber_grupo"), 6);
        assert!(tem_coluna(&con, "receber_grupo", "teste").unwrap());
        let marcados: i64 = con
            .query_row("SELECT COUNT(*) FROM receber_conta WHERE teste = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(marcados, 0);
        con.execute_batch("DROP TRIGGER queda;").unwrap();
        for _ in 0..2 {
            banco::criar_tabelas(&con).unwrap();
            assert_eq!((contas(&con), linhas(&con, "receber_conta"), linhas(&con, "receber_pagamento")), (4, 6, 6));
            for (fica, sai) in [(p1, h1), (p2, h2)] {
                assert!(conta_em(&con, P, sai).is_err());
                let m = meses_da_conta(&con, &c, P, fica).unwrap();
                let marcas: Vec<(&str, i64)> = m.iter().map(|m| (m.ambiente.as_str(), m.recebido)).collect();
                assert_eq!(marcas, [("", 40), ("", 40)]);
            }
            assert_eq!(conta(&con, p1).nome, "SALA DO CENTRO");
            assert_eq!(conta(&con, h3).nome, "SALA DO CENTRO (2)");
            assert_eq!(conta(&con, outro).nome, "ALUGUEL");
            assert!(!tabelas_antigas(&con).unwrap());
        }
        // e o banco continua recusando o mesmo serviço em duas contas
        assert!(con
            .execute(
                "INSERT INTO receber_grupo (prestador, tomador, servico, nome, criado_em) VALUES (?1, ?2, 's1', 'X', '')",
                [P, T],
            )
            .is_err());
    }

    /// A base da manhã de 22/12: o ambiente fica só no lançamento com nota. Queda no meio volta tudo.
    #[test]
    fn lancamento_sem_nota_passa_a_valer_nos_dois_ambientes() {
        let con = base();
        let c = ctx("2026-12-22");
        ambiente_no_lancamento(&con);
        con.execute_batch(&format!(
            "INSERT INTO receber_grupo (id, prestador, tomador, tomador_nome, nome, criado_em)
                 VALUES (1, '{P}', '{T}', 'Cliente', 'ACORDO', '');
             INSERT INTO receber_conta (id, prestador, grupo, descricao, referencia, valor, vencimento, origem,
                     nota_chave, teste, criado_em)
                 VALUES (1, '{P}', 1, '', '2026-12', 100, '2026-12-01', 'manual', '', 1, ''),
                        (2, '{P}', 1, '', '2026-12', 100, '2026-12-02', 'manual', '', 0, ''),
                        (3, '{P}', 1, '', '2026-12', 100, '2026-12-03', 'emissao', 'A', 1, ''),
                        (4, '{P}', 1, '', '2026-12', 100, '2026-12-04', 'emissao', 'B', 0, ''),
                        (5, '{P}', 1, '', '2026-12', 100, '2026-12-05', 'manual', '', 1, '');
             INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, nota_chave, teste, criado_em)
                 VALUES (1, '{P}', '2026-12-10', 'pix', 40, '', 1, ''),
                        (5, '{P}', '2026-12-10', 'pix', 30, 'C', 1, '');
             CREATE TRIGGER queda BEFORE UPDATE ON receber_conta BEGIN SELECT RAISE(ABORT, 'queda'); END;"
        ))
        .unwrap();
        assert!(tabelas_antigas(&con).unwrap());
        assert!(banco::criar_tabelas(&con).is_err());
        assert!(tem_coluna(&con, "receber_conta", "teste").unwrap());
        assert!(!tem_coluna(&con, "receber_conta", "ambiente").unwrap());
        con.execute_batch("DROP TRIGGER queda;").unwrap();
        for _ in 0..2 {
            banco::criar_tabelas(&con).unwrap();
            let m = meses_da_conta(&con, &c, P, 1).unwrap();
            let marcas: Vec<(&str, i64)> = m.iter().map(|m| (m.ambiente.as_str(), m.recebido)).collect();
            assert_eq!(marcas, [("", 40), ("", 0), ("2", 0), ("1", 0), ("2", 30)]);
            assert!(!tem_coluna(&con, "receber_conta", "teste").unwrap());
            assert!(!tem_coluna(&con, "receber_pagamento", "teste").unwrap());
            assert!(!tabelas_antigas(&con).unwrap());
            let tipos: Vec<&str> = m.iter().map(|m| m.tipo.as_str()).collect();
            assert_eq!(tipos, ["devedor"; 5], "recebido em parte continua devendo");
        }
    }

    /// Base de 17/12: a coluna nasce, os lançamentos são reunidos e nada se perde.
    #[test]
    fn lancamentos_antigos_sao_reunidos_por_servico() {
        let con = base();
        ambiente_no_lancamento(&con);
        con.execute_batch(
            "DROP INDEX receber_conta_grupo; ALTER TABLE receber_conta DROP COLUMN grupo;
             DROP TABLE receber_grupo;",
        )
        .unwrap();
        let antiga = |servico: &str, descricao: &str, parcela: i64, parcelas: i64, nota: &str, teste: i64| {
            con.execute(
                "INSERT INTO receber_conta (prestador, tomador, tomador_nome, servico, servico_nome,
                     descricao, valor, vencimento, origem, parcela, parcelas, nota_chave, nota_numero,
                     teste, criado_em)
                 VALUES (?1, ?2, 'Cliente', ?3, ?4, ?5, 100, '2026-12-10', 'manual', ?6, ?7, ?8, ?8, ?9,
                         '2026-12-01T08:00:00')",
                params![
                    P, T, servico, if servico.is_empty() { "" } else { "Aluguel" }, descricao, parcela,
                    parcelas, nota, teste
                ],
            )
            .unwrap();
            con.last_insert_rowid()
        };
        let a = antiga(S, "Aluguel (1/2)", 1, 2, "", 0);
        let b = antiga(S, "Aluguel (2/2)", 2, 2, "", 0);
        let n = antiga(S, "NFS-e nº 7", 0, 0, "7", 0);
        let h = antiga(S, "NFS-e nº 8", 0, 0, "8", 1);
        let avulsa = antiga("", "NFS-e nº 9", 0, 0, "9", 0);
        let acordo = antiga("", "Acordo (1/2)", 1, 2, "", 0);
        let extra = antiga(S, "Multa", 0, 0, "", 0);
        // sem serviço e com o nome de um que já tem conta: juntos, numa só
        let iguais = [antiga("", "Aluguel (1/2)", 1, 2, "", 0), antiga("", "Aluguel (2/2)", 2, 2, "", 0)];
        con.execute(
            "INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, criado_em)
             VALUES (?1, ?2, '2026-12-10', 'pix', 100, '')",
            params![a, P],
        )
        .unwrap();
        for _ in 0..2 {
            banco::criar_tabelas(&con).unwrap();
            let c = ctx("2026-12-18");
            let de = |id: i64| conta(&con, mes(&con, &c, id).conta);
            assert_eq!(contas(&con), 4);
            assert_eq!((de(a).id, de(a).nome.as_str(), de(a).servico.as_str()), (de(b).id, "ALUGUEL", S));
            assert_eq!((de(n).id, de(extra).id), (de(a).id, de(a).id));
            assert_eq!(de(h).id, de(a).id);
            let ambientes = [h, n, a].map(|id| mes(&con, &c, id).ambiente);
            assert_eq!(ambientes, ["2", "1", ""]);
            assert_eq!(de(avulsa).nome, "NOTAS AVULSAS");
            assert_eq!((de(acordo).nome.as_str(), de(acordo).servico.as_str()), ("ACORDO", ""));
            assert_eq!((de(iguais[0]).id, de(iguais[0]).nome.as_str()), (de(iguais[1]).id, "ALUGUEL (2)"));
            assert_eq!((mes(&con, &c, b).descricao.as_str(), mes(&con, &c, b).tipo.as_str()), ("Dezembro/2026", "devedor"));
            assert_eq!(mes(&con, &c, extra).descricao, "Multa");
            let primeiro = mes(&con, &c, a);
            assert_eq!(
                (primeiro.situacao.as_str(), primeiro.descricao.as_str(), primeiro.recebido),
                ("credito", "Dezembro/2026", 100),
                "recebido e sem nota: foi pago antecipado"
            );
            assert_eq!(mes(&con, &c, n).descricao, "");
        }
    }

    /// O crédito de cliente: incluído, usado numa nota e num saldo devedor, devolvido pelo estorno e descontado.
    #[test]
    fn credito_do_cliente_do_comeco_ao_fim() {
        let con = base();
        let c = ctx("2026-12-22");
        let novo = credito(&con, &c, 30000, "2026-12-20");
        let antigo = credito(&con, &c, 20000, "2026-12-01");
        let m = mes(&con, &c, novo);
        assert_eq!((m.situacao.as_str(), m.recebido, m.saldo, m.vencimento.as_str()), ("credito", 30000, 0, "2026-12-20"));
        assert_eq!((livre(&con, false), livre(&con, true)), (50000, 50000));
        // a nota usa 25.000: tudo do mais antigo e o que falta do outro
        let p = pedido(vec![pg("2026-12-22", "credito", 25000), pg("2026-12-22", "pix", 5000)], vec![], 30000);
        conferir_pedido_em(&con, P, T, false, &p).unwrap();
        registrar_nota_em(&con, &c, P, T, S, &nota("A", 30000, false), &p).unwrap();
        assert_eq!(livre(&con, false), 25000);
        assert_eq!(livre(&con, true), 50000, "a nota de produção não gasta o de homologação");
        let usos: Vec<(i64, i64)> = con
            .prepare("SELECT credito, valor FROM receber_pagamento WHERE nota_chave = 'A' ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(usos, [(antigo, 20000), (novo, 5000), (0, 5000)]);
        // mais do que há: recusado antes de emitir
        let demais = pedido(vec![pg("2026-12-22", "credito", 25001)], vec![], 25001);
        let e = conferir_pedido_em(&con, P, T, false, &demais).unwrap_err();
        assert!(e.msg.contains("R$ 250,00") && e.msg.contains("R$ 250,01"), "{}", e.msg);
        // com a nota já autorizada, ela entra e o que faltou fica a receber
        let r = registrar_nota_em(&con, &c, P, T, S, &nota("B", 25001, true), &PedidoEmissao { valor: 25001, ..demais.clone() }).unwrap();
        assert_eq!(r["recebido"].as_i64(), Some(25001), "em homologação ainda havia crédito");
        let r = registrar_nota_em(&con, &c, P, T, S, &nota("C", 25001, false), &demais).unwrap();
        assert_eq!((r["recebido"].as_i64(), r["agendado"].as_i64()), (Some(25000), Some(1)));
        assert_eq!(livre(&con, false), 0);
        // estornar o uso devolve o crédito
        let uso: i64 = con
            .query_row("SELECT id FROM receber_pagamento WHERE nota_chave = 'C' AND credito = ?1", [novo], |r| r.get(0))
            .unwrap();
        estornar_pagamento_em(&con, &c, P, uso, "Engano").unwrap();
        assert_eq!(livre(&con, false), 25000);
        // abater num saldo devedor e descontar uma parte
        let divida = lancar(&con, &c, 9000, "2026-12-20", 0)[0];
        baixar(&con, &c, divida, &[pg("2026-12-22", "credito", 9000)]).unwrap();
        assert_eq!((mes(&con, &c, divida).situacao.as_str(), livre(&con, false)), ("quitada", 16000));
        assert!(baixar(&con, &c, novo, &[pg("2026-12-22", "pix", 1)]).is_err());
        let a = do_cliente(json!({"de": 16000, "valor": 4999, "forma": "dinheiro", "motivo": "Devolvido"}));
        assert_eq!(descontar_credito_em(&con, &c, P, &a).unwrap()["disponivel"], 11001);
        // o crédito vale para o cliente inteiro, em qualquer conta, e só para ele
        let q = PerguntaDaNota { servico: servico("serv9", "OUTRO"), ..pergunta() };
        assert_eq!(conta_da_nota(&con, P, &q).unwrap()["credito"], 11001);
        let q = PerguntaDaNota { tomador: OUTRO.into(), ..pergunta() };
        assert_eq!(conta_da_nota(&con, P, &q).unwrap()["credito"], 0);
    }

    fn vinculo(protocolo: &str) -> VinculoDaEmissao {
        VinculoDaEmissao { prestador: P.into(), protocolo: protocolo.into() }
    }

    fn reservar(con: &Connection, c: &Ctx, protocolo: &str, teste: bool, p: &PedidoEmissao) -> Res<()> {
        reservar_em(con, c, &vinculo(protocolo), T, S, ambiente_da_nota(teste), p)
    }

    /// Enquanto a SEFIN não responde, o crédito da nota não serve para mais nada.
    #[test]
    fn credito_fica_reservado_durante_a_emissao() {
        let con = base();
        let c = ctx("2026-12-22");
        credito(&con, &c, 1000, "2026-12-01");
        let divida = lancar(&con, &c, 900, "2026-12-20", 0)[0];
        let com = |valor: i64| pedido(vec![pg("2026-12-22", "credito", valor)], vec![], valor);
        let reservado = || listar(&con, &c, P).unwrap()["creditos"][0]["reservado"].clone();
        reservar(&con, &c, "a1", false, &com(700)).unwrap();
        assert_eq!((livre(&con, false), livre(&con, true)), (300, 1000), "homologação não tem com isso");
        assert_eq!(reservado(), json!({"1": 700, "2": 0}));
        // outra nota, uma baixa e o desconto contam só com o resto
        let e = reservar(&con, &c, "b2", false, &com(301)).unwrap_err();
        assert!(e.msg.contains("é de R$ 3,00, e o pagamento usa R$ 3,01. Outros R$ 7,00 estão reservados"), "{}", e.msg);
        let e = baixar(&con, &c, divida, &[pg("2026-12-22", "credito", 301)]).unwrap_err();
        assert!(e.msg.contains("reservados"), "{}", e.msg);
        let descontar = |de: i64, valor: i64, homologacao: bool| {
            let a = json!({"de": de, "valor": valor, "forma": "pix", "motivo": "Devolvido", "homologacao": homologacao});
            descontar_credito_em(&con, &c, P, &do_cliente(a))
        };
        assert!(descontar(1000, 1000, false).unwrap_err().msg.contains("agora é de R$ 3,00"));
        assert!(descontar(300, 301, false).unwrap_err().msg.contains("tem R$ 3,00"));
        assert!(descontar(1000, 301, true).unwrap_err().msg.contains("até R$ 3,00"), "vista de homologação");
        // o mesmo pedido, repetido depois de uma queda, troca a própria reserva
        reservar(&con, &c, "a1", false, &com(800)).unwrap();
        assert_eq!((livre(&con, false), linhas(&con, "receber_vinculo")), (200, 1));
        baixar(&con, &c, divida, &[pg("2026-12-22", "credito", 200)]).unwrap();
        assert_eq!(livre(&con, false), 0);
        // a nota saiu: a reserva vira uso, com o valor inteiro
        con.execute("DELETE FROM receber_vinculo WHERE protocolo = 'a1'", []).unwrap();
        let r = registrar_nota_em(&con, &c, P, T, S, &nota("A", 800, false), &com(800)).unwrap();
        assert_eq!((r["recebido"].as_i64(), r["agendado"].as_i64()), (Some(800), Some(0)));
        assert_eq!((livre(&con, false), livre(&con, true), reservado()), (0, 800, json!({"1": 0, "2": 0})));
        // já enviado com este protocolo: o pedido repetido só busca o resultado, sem conferir de novo
        con.execute(
            "INSERT INTO emissao_operacao (prestador, protocolo, solicitacao, dps, situacao) VALUES (?1, 'a1', '', '1', 'emitida')",
            [P],
        )
        .unwrap();
        reservar(&con, &c, "a1", false, &com(800)).unwrap();
        assert!(reservar(&con, &c, "c3", false, &com(1)).is_err());
        // a reserva é do cliente: a de outro, ou a de um sem documento com outro nome, não conta
        let doutro = Reserva { tomador: String::new(), nome: "Ana".into(), ambiente: "1", valor: 5 };
        let soma = |nome: &str| soma_reservada(std::slice::from_ref(&doutro), &Cliente { documento: "", nome }, "1");
        assert_eq!((soma("Ana"), soma("Bia")), (5, 0));
    }

    /// O pedido vale para o que a pessoa viu: o que outra já recebeu ou lançou no meio não passa.
    #[test]
    fn a_baixa_e_a_exclusao_valem_para_o_que_a_tela_mostrava() {
        let con = base();
        let c = ctx("2026-12-22");
        let id = lancar(&con, &c, 1000, "2026-12-20", 0)[0];
        let aberta = com_baixa(janela_de(&con, &c, json!({"lancamento": id})), id, &[pg("2026-12-22", "pix", 1000)]);
        baixar(&con, &c, id, &[pg("2026-12-22", "pix", 400)]).unwrap();
        assert!(salvar_registro_em(&con, &c, P, &aberta).unwrap_err().msg.contains("mudaram"));
        // o pagamento que outra pessoa estornou no meio também conta
        let aberta = janela_de(&con, &c, json!({"lancamento": id}));
        estornar_pagamento_em(&con, &c, P, aberta["recebidos"][0]["id"].as_i64().unwrap(), "Engano").unwrap();
        assert!(salvar_registro_em(&con, &c, P, &aberta).unwrap_err().msg.contains("mudaram"));
        assert_eq!((mes(&con, &c, id).saldo, mes(&con, &c, id).valor), (1000, 1000));
        let conta = mes(&con, &c, id).conta;
        conferir_lancamentos(&con, &c, P, conta, 1).unwrap();
        lancar(&con, &c, 5, "2026-12-20", 0);
        assert!(conferir_lancamentos(&con, &c, P, conta, 1).unwrap_err().msg.contains("mudaram"));
    }

    /// Vários computadores no mesmo instante, cada um com a sua conexão ao banco, como no servidor: o
    /// primeiro passa, e os outros são recusados com o motivo.
    #[test]
    fn computadores_ao_mesmo_tempo_nao_recebem_nem_gastam_duas_vezes() {
        const PCS: usize = 12;
        let pasta = std::env::temp_dir().join(format!("baiacu-pagamentos-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let banco = pasta.join("dados.db");
        let _ = std::fs::remove_file(&banco);
        let abrir = || {
            let con = Connection::open(&banco).unwrap();
            con.busy_timeout(std::time::Duration::from_secs(30)).unwrap();
            con
        };
        let con = abrir();
        con.pragma_update(None, "journal_mode", "WAL").unwrap();
        banco::criar_tabelas(&con).unwrap();
        let c = ctx("2026-12-22");
        let id = lancar(&con, &c, 1000, "2026-12-20", 0)[0];
        credito(&con, &c, 1000, "2026-12-01");
        // todos com a janela aberta em cima dos mesmos valores, apertando o botão juntos
        let juntos = |fazer: &(dyn Fn(&Connection, usize) -> Res<()> + Sync)| -> Vec<String> {
            let largada = std::sync::Barrier::new(PCS);
            std::thread::scope(|s| {
                let pcs: Vec<_> = (0..PCS)
                    .map(|i| {
                        let (largada, abrir) = (&largada, &abrir);
                        s.spawn(move || {
                            let mut con = abrir();
                            largada.wait();
                            let tx = con.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
                            fazer(&tx, i).map(|()| tx.commit().unwrap()).err().map(|e| e.msg)
                        })
                    })
                    .collect();
                pcs.into_iter().filter_map(|pc| pc.join().unwrap()).collect()
            })
        };
        // a baixa do mesmo lançamento
        let aberta = com_baixa(janela_de(&con, &c, json!({"lancamento": id})), id, &[pg("2026-12-22", "pix", 300)]);
        let recusas = juntos(&|con, _| salvar_registro_em(con, &c, P, &aberta).map(drop));
        assert_eq!(recusas.len(), PCS - 1, "{recusas:?}");
        assert!(recusas.iter().all(|e| e.contains("mudaram")), "{recusas:?}");
        assert_eq!((mes(&con, &c, id).recebido, linhas(&con, "receber_pagamento")), (300, 2));
        // o mesmo crédito em notas diferentes: cabem três de 300 em 1.000
        let recusas = juntos(&|con, i| {
            let p = pedido(vec![pg("2026-12-22", "credito", 300)], vec![], 300);
            reservar(con, &c, &format!("p{i}"), false, &p)
        });
        assert_eq!((recusas.len(), livre(&con, false)), (PCS - 3, 100), "{recusas:?}");
        assert!(recusas.iter().all(|e| e.contains("reservados")), "{recusas:?}");
        // o crédito incluído por dois operadores de uma vez entra uma vez só
        let recusas = juntos(&|con, _| {
            let a = json!({"de": 100, "valor": 50, "data": "2026-12-22", "forma": "pix"});
            incluir_credito_em(con, &c, P, &do_cliente(a)).map(drop)
        });
        assert_eq!((recusas.len(), livre(&con, false)), (PCS - 1, 150), "{recusas:?}");
        // cada um descontando o que via
        let recusas = juntos(&|con, _| {
            let a = json!({"de": 150, "valor": 150, "forma": "pix", "motivo": "Devolvido"});
            descontar_credito_em(con, &c, P, &do_cliente(a)).map(drop)
        });
        assert_eq!((recusas.len(), livre(&con, false)), (PCS - 1, 0), "{recusas:?}");
        drop(con);
        let _ = std::fs::remove_dir_all(&pasta);
    }

    /// A nota cancelada leva tudo dela para PENDÊNCIAS, onde nada muda a não ser resolvendo.
    #[test]
    fn nota_cancelada_vai_para_pendencias_e_nao_se_mexe_por_fora() {
        let con = base();
        let c = ctx("2026-12-22");
        let p = pedido(vec![pg("2026-12-20", "pix", 400)], vec![ag("2027-01-10", 600)], 1000);
        let r = registrar_nota_em(&con, &c, P, T, S, &nota("A", 1000, false), &p).unwrap();
        let id_conta = r["conta"].as_i64().unwrap();
        let ids: Vec<i64> = r["lancamentos"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
        let mudanca = Mudanca::Pendente { nota: "A".into(), motivo: "cancelada", em: "2026-12-22T09:00:00-03:00".into() };
        assert_eq!(aplicar_mudanca(&con, &c, P, &mudanca).unwrap(), 2);
        assert_eq!(aplicar_mudanca(&con, &c, P, &mudanca).unwrap(), 0, "outra passada não muda nada");
        let antes = [em("devedor", 400, 400, "A", "pendencia"), em("devedor", 600, 0, "A", "pendencia")];
        assert_eq!(estado(&con, &c, id_conta), antes);
        let m = mes(&con, &c, ids[0]);
        assert_eq!(nota_da_pendencia(&m), "NFS-e nº 42, cancelada em 22/12/2026");
        let pagamento: i64 = con.query_row("SELECT id FROM receber_pagamento", [], |r| r.get(0)).unwrap();
        let recusas = [
            cancelar_em(&con, &c, P, &Alvo::Mes(ids[1]), "Engano").err(),
            cancelar_em(&con, &c, P, &Alvo::Meses(ids.clone()), "Engano").err(),
            excluir_em(&con, &c, P, &Alvo::Mes(ids[1])).err(),
            baixar(&con, &c, ids[1], &[pg("2026-12-22", "pix", 1)]).err(),
            estornar_pagamento_em(&con, &c, P, pagamento, "Engano").err(),
        ];
        for (i, e) in recusas.into_iter().enumerate() {
            assert!(e.as_ref().is_some_and(|e| e.msg.contains("PENDÊNCIAS")), "{i}: {e:?}");
        }
        assert!(cancelar_em(&con, &c, P, &Alvo::Conta(id_conta), "Fim").is_err(), "nada em aberto além da pendência");
        assert_eq!(estado(&con, &c, id_conta), antes);
        assert_eq!(acoes(&con, json!({"conta": id_conta}))[0], "Foi para PENDÊNCIAS");
    }

    /// Os três destinos de uma pendência.
    #[test]
    fn a_pendencia_se_resolve_de_tres_jeitos() {
        // Uma nota com 400 em Pix, 100 de crédito e 500 agendados, já cancelada.
        let cenario = |recebida: bool| {
            let con = base();
            let c = ctx("2026-12-22");
            credito(&con, &c, 100, "2026-12-01");
            let p = if recebida {
                pedido(vec![pg("2026-12-20", "pix", 400), pg("2026-12-20", "credito", 100)], vec![ag("2027-01-10", 500)], 1000)
            } else {
                pedido(vec![], vec![ag("2027-01-10", 1000)], 1000)
            };
            let r = registrar_nota_em(&con, &c, P, T, S, &nota("A", 1000, false), &p).unwrap();
            let mudanca = Mudanca::Pendente { nota: "A".into(), motivo: "cancelada", em: "2026-12-22T09:00:00".into() };
            aplicar_mudanca(&con, &c, P, &mudanca).unwrap();
            (con, c, r["conta"].as_i64().unwrap())
        };
        // 1. crédito de cliente: o que entrou em dinheiro; o que veio de crédito volta para ele
        let (con, c, id) = cenario(true);
        assert_eq!(livre(&con, false), 0);
        assert!(resolver_pendencia_em(&con, &c, P, "A", DEVEDOR, "").unwrap_err().msg.contains("recebidos"));
        assert!(resolver_pendencia_em(&con, &c, P, "A", "apagar", "").is_err());
        let r = resolver_pendencia_em(&con, &c, P, "A", CREDITO, "").unwrap();
        assert_eq!((r["credito"].as_i64(), livre(&con, false)), (Some(400), 500));
        assert_eq!(estado(&con, &c, id), [em("devedor", 500, 0, "", "cancelada")], "o crédito sai da conta");
        let m = mes(&con, &c, con.query_row("SELECT MIN(id) FROM receber_conta WHERE valor = 400", [], |r| r.get(0)).unwrap());
        assert_eq!((m.tipo.as_str(), m.recebido, m.situacao.as_str()), ("credito", 400, "credito"));
        assert_eq!(linhas(&con, "receber_grupo WHERE credito = 1"), 1, "junto do que ele já tinha");
        assert_eq!((m.descricao.as_str(), m.ambiente.as_str()), ("Crédito da NFS-e nº 42", ""));
        assert_eq!(m.observacao, "Era da NFS-e nº 42, cancelada em 22/12/2026.");
        assert!(resolver_pendencia_em(&con, &c, P, "A", CREDITO, "").unwrap_err().msg.contains("já foi resolvida"));
        // 2. devolvido: tudo estornado e cancelado, com o motivo; o crédito usado volta
        let (con, c, id) = cenario(true);
        assert!(resolver_pendencia_em(&con, &c, P, "A", "devolver", "").is_err(), "sem motivo");
        resolver_pendencia_em(&con, &c, P, "A", "devolver", "Pix devolvido").unwrap();
        assert_eq!(
            estado(&con, &c, id),
            [em("devedor", 500, 0, "", "cancelada"), em("devedor", 500, 0, "", "cancelada")]
        );
        assert_eq!(livre(&con, false), 100);
        // 3. nada recebido: continua devendo
        let (con, c, id) = cenario(false);
        resolver_pendencia_em(&con, &c, P, "A", DEVEDOR, "").unwrap();
        assert_eq!(estado(&con, &c, id), [em("devedor", 1000, 0, "", "aberta")]);
        assert_eq!(meses_da_conta(&con, &c, P, id).unwrap()[0].descricao, "Cobrança da NFS-e nº 42");
        // o crédito da pendência paga outra nota, como forma de pagamento
        let (con, c, _) = cenario(true);
        resolver_pendencia_em(&con, &c, P, "A", CREDITO, "").unwrap();
        let p = pedido(vec![pg("2026-12-22", "credito", 450)], vec![], 450);
        conferir_pedido_em(&con, P, T, false, &p).unwrap();
        registrar_nota_em(&con, &c, P, T, S, &nota("B", 450, false), &p).unwrap();
        assert_eq!(livre(&con, false), 50);
    }

    /// Uma queda em qualquer gravação de resolver a pendência volta tudo.
    #[test]
    fn queda_ao_resolver_a_pendencia_volta_tudo() {
        let mut con = base();
        let c = ctx("2026-12-22");
        credito(&con, &c, 100, "2026-12-01");
        let p = pedido(vec![pg("2026-12-20", "pix", 400), pg("2026-12-20", "credito", 100)], vec![ag("2027-01-10", 500)], 1000);
        let id = registrar_nota_em(&con, &c, P, T, S, &nota("A", 1000, false), &p).unwrap()["conta"].as_i64().unwrap();
        let mudanca = Mudanca::Pendente { nota: "A".into(), motivo: "cancelada", em: String::new() };
        aplicar_mudanca(&con, &c, P, &mudanca).unwrap();
        let antes = estado(&con, &c, id);
        for queda in [
            "BEFORE UPDATE OF estornado ON receber_pagamento",
            "BEFORE UPDATE OF nota_chave ON receber_pagamento",
            "BEFORE UPDATE OF grupo ON receber_conta WHEN OLD.vencimento = '2027-01-10'",
            "BEFORE INSERT ON receber_historico",
        ] {
            con.execute_batch(&format!("CREATE TRIGGER queda {queda} BEGIN SELECT RAISE(ABORT, 'queda'); END;")).unwrap();
            for (destino, motivo) in [(CREDITO, ""), ("devolver", "Devolvido")] {
                let tx = con.transaction().unwrap();
                let r = resolver_pendencia_em(&tx, &c, P, "A", destino, motivo);
                drop(tx);
                // devolvendo, não sobra pagamento para soltar da nota
                assert!(r.is_err() || (destino == "devolver" && queda.contains("nota_chave")), "{queda} {destino}");
                assert_eq!(estado(&con, &c, id), antes, "{queda} {destino}");
            }
            con.execute_batch("DROP TRIGGER queda;").unwrap();
        }
    }

    /// Cancelar e excluir vários de uma vez: ou todos, ou nenhum.
    #[test]
    fn lote_e_tudo_ou_nada() {
        let con = base();
        let c = ctx("2026-12-22");
        let ids = lancar(&con, &c, 1000, "2026-12-05", 4);
        let id_conta = mes(&con, &c, ids[0]).conta;
        let ler = |v: Value| Alvo::ler(&v);
        assert_eq!(ler(json!({"meses": [3, 1, 3]})).unwrap(), Alvo::Meses(vec![1, 3]));
        assert!(ler(json!({"meses": []})).is_err());
        assert!(ler(json!({"meses": [1, "x"]})).is_err());
        assert!(ler(json!({"meses": (0..1001).collect::<Vec<i64>>()})).is_err());
        baixar(&con, &c, ids[0], &[pg("2026-12-05", "pix", 10)]).unwrap();
        let e = excluir_em(&con, &c, P, &Alvo::Meses(ids.clone())).unwrap_err();
        assert!(e.msg.contains("com pagamentos recebidos: 1"), "{}", e.msg);
        assert_eq!(linhas(&con, "receber_conta"), 4);
        assert_eq!(ids_de(&cancelar_em(&con, &c, P, &Alvo::Meses(ids[..2].to_vec()), "Fim do contrato").unwrap()), ids[..2]);
        assert!(cancelar_em(&con, &c, P, &Alvo::Meses(ids.clone()), "De novo").unwrap_err().msg.contains("já cancelados"));
        assert!(!mes(&con, &c, ids[2]).cancelada);
        assert_eq!(ids_de(&excluir_em(&con, &c, P, &Alvo::Meses(ids[1..].to_vec())).unwrap()), ids[1..]);
        assert_eq!((resumo(&con, &c, id_conta).len(), contas(&con)), (1, 1));
        // de outro prestador, ou um que não existe: nada
        assert!(cancelar_em(&con, &c, OUTRO, &Alvo::Meses(vec![ids[0]]), "Engano").is_err());
        assert!(reabrir_em(&con, &c, P, &Alvo::Meses(vec![ids[0], 999])).is_err());
        assert!(mes(&con, &c, ids[0]).cancelada);
    }

    /// Saiu da contingência ou foi substituída: os lançamentos seguem na nota nova, com o valor dela.
    #[test]
    fn a_nota_nova_leva_os_lancamentos_e_a_diferenca() {
        let cenario = |recebido: i64, agendados: &[i64]| {
            let con = base();
            let c = ctx("2026-12-22");
            let agendamentos: Vec<_> = agendados.iter().zip(["2027-01-10", "2027-02-10"]).map(|(v, d)| ag(d, *v)).collect();
            let pagos = if recebido > 0 { vec![pg("2026-12-20", "pix", recebido)] } else { vec![] };
            let valor = recebido + agendados.iter().sum::<i64>();
            let p = pedido(pagos, agendamentos, valor);
            let fila = NotaResumo::na_fila("ab12", "2_900_000000101~f00", false, &p);
            assert_eq!((fila.chave.as_str(), fila.numero.as_str()), ("fila:ab12", "101"));
            let id = registrar_nota_em(&con, &c, P, T, S, &fila, &p).unwrap()["conta"].as_i64().unwrap();
            (con, c, id)
        };
        let valores = |con: &Connection, c: &Ctx, id: i64| -> Vec<(i64, i64)> {
            meses_da_conta(con, c, P, id).unwrap().iter().map(|m| {
                assert_eq!((m.nota_chave.as_str(), m.nota_numero.as_str(), m.pendencia.as_str()), ("A", "42", ""));
                (m.valor, m.recebido)
            }).collect()
        };
        for (recebido, agendados, valor, esperado) in [
            (400, &[300, 300][..], 1000, vec![(400, 400), (300, 0), (300, 0)]),
            (400, &[300, 300][..], 1050, vec![(400, 400), (300, 0), (350, 0)]),
            (400, &[300, 300][..], 650, vec![(400, 400), (250, 0)]),
            (400, &[300, 300][..], 390, vec![(400, 400)]),
            (400, &[][..], 450, vec![(400, 400), (50, 0)]),
            (0, &[1000][..], 900, vec![(900, 0)]),
        ] {
            let (con, c, id) = cenario(recebido, agendados);
            // passou pelas pendências (envio cancelado sem confirmação) e apareceu autorizada
            let pendente = Mudanca::Pendente { nota: "fila:ab12".into(), motivo: "conferir", em: c.agora.clone() };
            aplicar_mudanca(&con, &c, P, &pendente).unwrap();
            let m = meses_da_conta(&con, &c, P, id).unwrap().remove(0);
            assert!(nota_da_pendencia(&m).starts_with("DPS nº 101, com o envio cancelado, sem a confirmação"));
            let trocar = Mudanca::Trocar { de: "fila:ab12".into(), para: nota("A", valor, false), antes: None };
            assert!(aplicar_mudanca(&con, &c, P, &trocar).unwrap() > 0);
            assert_eq!(aplicar_mudanca(&con, &c, P, &trocar).unwrap(), 0, "só uma vez");
            assert_eq!(valores(&con, &c, id), esperado, "{recebido} {agendados:?} {valor}");
        }
        // na substituição a diferença é entre as notas
        let (con, c, id) = cenario(400, &[600]);
        let trocar = Mudanca::Trocar { de: "fila:ab12".into(), para: nota("A", 1100, false), antes: Some(1000) };
        aplicar_mudanca(&con, &c, P, &trocar).unwrap();
        assert_eq!(valores(&con, &c, id), [(400, 400), (700, 0)]);
        assert_eq!(acoes(&con, json!({"conta": id}))[0], "Nota autorizada");
    }

    /// Base com a versão de 22/12 à tarde: ganha pendência, tipo e crédito sem perder nada, e uma queda no
    /// meio recomeça do zero.
    #[test]
    fn lancamentos_por_mes_ganham_nome_e_tipo() {
        let con = base();
        let c = ctx("2026-12-22");
        sem_credito_nem_pendencia(&con);
        con.execute_batch(&format!(
            "INSERT INTO receber_grupo (id, prestador, tomador, tomador_nome, nome, criado_em)
                 VALUES (1, '{P}', '{T}', 'Cliente', 'ACORDO', '');
             INSERT INTO receber_conta (id, prestador, grupo, descricao, referencia, valor, vencimento, origem,
                     nota_chave, cancelada, criado_em)
                 VALUES (1, '{P}', 1, '', '2026-12', 212000, '2026-12-01', 'manual', '', 0, ''),
                        (2, '{P}', 1, 'Multa', '2027-03', 100, '2026-12-02', 'manual', '', 0, ''),
                        (3, '{P}', 1, '', '2026-11', 100, '2026-12-03', 'emissao', 'A', 0, ''),
                        (4, '{P}', 1, '', '2026-10', 100, '2026-12-04', 'manual', '', 1, '');
             INSERT INTO receber_pagamento (conta, prestador, data, forma, valor, nota_chave, estornado, criado_em)
                 VALUES (1, '{P}', '2026-12-21', 'pix', 200000, '', 0, ''),
                        (1, '{P}', '2026-12-21', 'dinheiro', 12000, '', 0, ''),
                        (1, '{P}', '2026-12-21', 'pix', 5000, '', 1, ''),
                        (3, '{P}', '2026-12-21', 'pix', 100, 'A', 0, ''),
                        (4, '{P}', '2026-12-21', 'pix', 100, '', 0, '');
             CREATE TRIGGER queda BEFORE UPDATE ON receber_conta BEGIN SELECT RAISE(ABORT, 'queda'); END;"
        ))
        .unwrap();
        assert!(tabelas_antigas(&con).unwrap());
        assert!(banco::criar_tabelas(&con).is_err());
        assert!(!tem_coluna(&con, "receber_conta", "pendencia").unwrap());
        assert!(!tem_coluna(&con, "receber_pagamento", "credito").unwrap());
        con.execute_batch("DROP TRIGGER queda;").unwrap();
        for _ in 0..2 {
            banco::criar_tabelas(&con).unwrap();
            assert!(!tabelas_antigas(&con).unwrap());
            // o crédito fica à parte: na conta 1 continuam os outros três
            assert_eq!(meses_da_conta(&con, &c, P, 1).unwrap().iter().map(|m| m.id).collect::<Vec<_>>(), [2, 3, 4]);
            let lidos: Vec<(String, String, String)> = [1, 2, 3, 4]
                .map(|id| mes(&con, &c, id))
                .into_iter()
                .map(|m| (m.descricao, m.tipo, m.situacao))
                .collect();
            let l = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
            assert_eq!(
                lidos,
                [
                    l("Dezembro/2026", "credito", "credito"),
                    l("Multa", "devedor", "vencida"),
                    l("", "devedor", "quitada"),
                    l("Outubro/2026", "devedor", "cancelada"),
                ]
            );
            assert_eq!((livre(&con, false), livre(&con, true)), (212000, 212000));
        }
    }
}
