//! Banco ÚNICO de dados do programa (database/dados.db).
//!
//! O ARQUIVO É CIFRADO POR INTEIRO (SQLCipher, AES-256 página a página): sem a chave ele não
//! revela nem o nome das tabelas. A chave bruta sai da SENHA MESTRA (o sal fica nos 16 primeiros
//! bytes do próprio arquivo, então dados.db + senha mestra bastam) e é a mesma que cada usuário
//! libera com a própria senha pelo database/dados.key — ver `chaves`. Aqui só entra a chave pronta:
//! `destrancar()` / `criar()`.
//!
//! O que mora AQUI: cadastro do prestador e tributos, série e contadores de numeração, grupos,
//! clientes e serviços, usuários e a chave embrulhada de cada um, segredos (certificado .pfx,
//! senha dele e do SMTP), a fila de contingência e a chave do banco de notas.
//!
//! Modelo dos cadastros: cada "arquivo .ini" é uma CHAVE lógica (ex.:
//! "pessoas/prestador/123/config_tomador.ini" — só um nome; a pasta não existe) com suas
//! (seção, opção, valor) na tabela `config`. Os módulos trabalham com `Ini` em memória.
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OptionalExtension, params};

use crate::caminhos;
use crate::contexto_cliente::PorCliente;
use crate::erro::{Erro, Res};
use crate::ini::Ini;

#[derive(Default)]
struct Estado {
    chave: Option<Vec<u8>>, // chave bruta (32 bytes); None = trancado
    sal: Option<Vec<u8>>,   // sal do cabeçalho do arquivo (16 bytes), par da chave
    iniciado: bool,
}

static ESTADO: PorCliente<Estado> = PorCliente::novo();

#[cfg(any(windows, feature = "servidor"))]
pub(crate) fn esquecer_cliente(pid: u32) {
    ESTADO.esquecer(pid);
}

pub const META_CHAVE_NOTAS: &str = "notas.chave"; // chave do database/notas.db, em hexadecimal
const TABELAS_BACKUP: [&str; 3] = ["arquivo", "config", "contador"];

pub fn caminho_db() -> PathBuf {
    caminhos::raiz().join("database").join("dados.db")
}

/// Coordena os processos Baiacu sem manter uma transação SQLite aberta.
pub(crate) fn reservar_acesso(exclusivo: bool) -> Res<fs::File> {
    let pasta = caminhos::raiz().join("database");
    fs::create_dir_all(&pasta)?;
    let arquivo = fs::OpenOptions::new().read(true).write(true)
        .create(true).truncate(false).open(pasta.join("baiacu-acesso.lock"))?;
    let resultado = if exclusivo { arquivo.try_lock() } else { arquivo.try_lock_shared() };
    match resultado {
        Ok(()) => Ok(arquivo),
        Err(std::fs::TryLockError::WouldBlock) => Err(Erro::novo(
            "BaseEmUso",
            if exclusivo {
                "A base está em uso. Encerre as operações locais ou a outra instância do Baiacu Server."
            } else {
                "A base está em uso exclusivo. Se estiver sob gestão do Baiacu Server, abra o Modo Cliente."
            },
        )),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

// ------------------------------------------------------------------------------- //
// Infra
// ------------------------------------------------------------------------------- //
/// Só dados do usuário sob pessoas/ são gerenciados pelo banco; o resto é arquivo.
pub fn gerenciado(caminho: &str) -> bool {
    let chave = caminhos::chave_logica(caminho);
    if !chave.starts_with("pessoas/") || chave.contains("/.shadow/") {
        return false;
    }
    let nome = chave.rsplit('/').next().unwrap_or("");
    chave.ends_with(".ini") || nome.starts_with("last_dps")
}

fn cabecalho(caminho: &Path) -> Vec<u8> {
    let mut buf = [0u8; 16];
    match fs::File::open(caminho) {
        Ok(mut f) => {
            let mut lidos = 0;
            while lidos < 16 {
                match f.read(&mut buf[lidos..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => lidos += n,
                }
            }
            buf[..lidos].to_vec()
        }
        Err(_) => Vec::new(),
    }
}

/// "novo" (o banco ainda não existe) ou "cifrado".
pub fn estado() -> &'static str {
    if cabecalho(&caminho_db()).len() == 16 {
        "cifrado"
    } else {
        "novo"
    }
}

/// Sal do banco cifrado: os 16 primeiros bytes do arquivo, legíveis sem chave.
pub fn sal_do_arquivo(caminho: Option<&Path>) -> Vec<u8> {
    cabecalho(caminho.unwrap_or(&caminho_db()))
}

pub fn destrancado() -> bool {
    ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).chave.is_some()
}

/// (chave, sal) em uso, ou None se trancado.
pub fn chave_atual() -> Option<(Vec<u8>, Vec<u8>)> {
    let e = ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match (&e.chave, &e.sal) {
        (Some(c), Some(s)) => Some((c.clone(), s.clone())),
        _ => None,
    }
}

/// A chave e o schema já foram validados pelo primeiro login no processo servidor.
#[cfg(feature = "servidor")]
pub(crate) fn preparar_sessao_servidor(chave: &[u8], sal: &[u8]) {
    let mut e = ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    e.chave = Some(chave.to_vec());
    e.sal = Some(sal.to_vec());
    e.iniciado = true;
}

fn pragma_chave(chave: &[u8], sal: &[u8]) -> String {
    // Chave BRUTA + sal: sem derivação por senha a cada conexão (o programa abre uma por
    // operação). Tem de ser o primeiro comando da conexão.
    format!(
        "PRAGMA key = \"x'{}{}'\";",
        hex::encode(chave),
        hex::encode(sal)
    )
}

/// Abre um arquivo de banco com (chave, sal).
pub fn abrir(caminho: &Path, chave: &[u8], sal: &[u8]) -> Res<Connection> {
    let con = Connection::open(caminho)?;
    con.busy_timeout(Duration::from_secs(30))?;
    con.execute_batch(&pragma_chave(chave, sal))?;
    Ok(con)
}

/// A chave decifra este arquivo? (Não muda o estado do módulo.)
pub fn chave_abre(caminho: &Path, chave: &[u8], sal: Option<&[u8]>) -> bool {
    let sal = match sal {
        Some(s) => s.to_vec(),
        None => sal_do_arquivo(Some(caminho)),
    };
    if sal.len() != 16 || chave.len() != 32 {
        return false;
    }
    let Ok(con) = Connection::open(caminho) else {
        return false;
    };
    let _ = con.busy_timeout(Duration::from_secs(30));
    // Chave errada faz o SQLCipher escrever o erro no stderr; aqui é resposta esperada.
    let _ = con.execute_batch("PRAGMA cipher_log_level = NONE;");
    if con.execute_batch(&pragma_chave(chave, &sal)).is_err() {
        return false;
    }
    con.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .is_ok()
}

/// Libera o banco deste processo com a chave bruta. false = a chave não é dele.
pub fn destrancar(chave: &[u8]) -> bool {
    let sal = sal_do_arquivo(None);
    if estado() != "cifrado" || !chave_abre(&caminho_db(), chave, Some(&sal)) {
        return false;
    }
    let mut e = ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    e.chave = Some(chave.to_vec());
    e.sal = Some(sal);
    e.iniciado = false;
    true
}

/// Cria o banco cifrado de uma instalação nova, já com a chave e o sal escolhidos.
pub fn criar(chave: &[u8], sal: &[u8]) -> Res<()> {
    if estado() != "novo" {
        return Err(Erro::runtime("O banco já existe; não será recriado."));
    }
    let db = caminho_db();
    if let Some(pai) = db.parent() {
        fs::create_dir_all(pai)?;
    }
    let _ = fs::remove_file(&db); // sobra de 0 byte de uma tentativa anterior
    {
        let mut e = ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        e.chave = Some(chave.to_vec());
        e.sal = Some(sal.to_vec());
        e.iniciado = false;
    }
    iniciar()
}

pub fn trancar() {
    let mut e = ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    e.chave = None;
    e.sal = None;
    e.iniciado = false;
}

fn abrir_atual() -> Res<Connection> {
    let Some((chave, sal)) = chave_atual() else {
        return Err(Erro::trancado(
            "O banco está trancado: entre com um usuário ou com a senha mestra.",
        ));
    };
    abrir(&caminho_db(), &chave, &sal)
}

/// Conexão pronta (schema garantido). Uma por operação, como sempre foi.
pub fn conn() -> Res<Connection> {
    iniciar()?;
    abrir_atual()
}

/// Schema atual (o que faltar é criado) — do banco em uso ou de um a ser restaurado.
pub fn criar_tabelas(con: &Connection) -> Res<()> {
    con.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS arquivo (
            nome TEXT PRIMARY KEY
        );
        CREATE TABLE IF NOT EXISTS revisao_tomador (
            arquivo TEXT PRIMARY KEY,
            revisao BLOB NOT NULL
        );
        CREATE TRIGGER IF NOT EXISTS revisao_tomador_ao_gravar
        AFTER INSERT ON arquivo WHEN NEW.nome GLOB 'pessoas/*/tomador/*/config_tomador.ini'
        BEGIN
            INSERT INTO revisao_tomador VALUES (NEW.nome, randomblob(16))
            ON CONFLICT(arquivo) DO UPDATE SET revisao = excluded.revisao;
        END;
        CREATE TRIGGER IF NOT EXISTS revisao_tomador_ao_mover
        AFTER UPDATE OF nome ON arquivo
        WHEN OLD.nome GLOB 'pessoas/*/tomador/*/config_tomador.ini'
        BEGIN
            DELETE FROM revisao_tomador WHERE arquivo = OLD.nome;
            INSERT INTO revisao_tomador VALUES (NEW.nome, randomblob(16))
            ON CONFLICT(arquivo) DO UPDATE SET revisao = excluded.revisao;
        END;
        CREATE TRIGGER IF NOT EXISTS revisao_tomador_ao_excluir
        AFTER DELETE ON arquivo WHEN OLD.nome GLOB 'pessoas/*/tomador/*/config_tomador.ini'
        BEGIN
            DELETE FROM revisao_tomador WHERE arquivo = OLD.nome;
        END;
        CREATE TABLE IF NOT EXISTS config (
            arquivo TEXT NOT NULL,
            secao   TEXT NOT NULL,
            opcao   TEXT NOT NULL,
            valor   TEXT NOT NULL,
            PRIMARY KEY (arquivo, secao, opcao)
        );
        CREATE TABLE IF NOT EXISTS contador (
            arquivo TEXT PRIMARY KEY,
            valor   TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS meta (
            chave TEXT PRIMARY KEY,
            valor TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS segredo (
            tipo  TEXT NOT NULL,
            chave TEXT NOT NULL,
            valor TEXT NOT NULL,
            PRIMARY KEY (tipo, chave)
        );
        CREATE TABLE IF NOT EXISTS chave_usuario (
            usuario_id INTEGER PRIMARY KEY,
            slot     TEXT NOT NULL,
            sal      BLOB NOT NULL,
            n        INTEGER NOT NULL,
            kek      BLOB NOT NULL,
            embrulho BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS pendente (
            prestador TEXT NOT NULL,
            id        TEXT NOT NULL,
            situacao  TEXT NOT NULL DEFAULT 'fila',
            meta      TEXT NOT NULL,
            xml       BLOB NOT NULL,
            config    TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (prestador, id, situacao)
        );
        CREATE TABLE IF NOT EXISTS dps_homologacao_livre (
            prestador TEXT NOT NULL,
            serie INTEGER NOT NULL,
            numero INTEGER NOT NULL,
            PRIMARY KEY (prestador, serie, numero)
        ) WITHOUT ROWID;
        -- Números de DPS reservados que a SEFIN certamente não processou, abaixo do último
        -- reservado: são os primeiros a ser usados de novo, na mesma série (a DPS é única por
        -- série e número). Vale para os dois ambientes. Substitui dps_homologacao_livre.
        CREATE TABLE IF NOT EXISTS dps_numero_livre (
            prestador TEXT NOT NULL,
            ambiente TEXT NOT NULL,
            serie INTEGER NOT NULL,
            numero INTEGER NOT NULL,
            PRIMARY KEY (prestador, ambiente, serie, numero)
        ) WITHOUT ROWID;
        INSERT OR IGNORE INTO dps_numero_livre (prestador, ambiente, serie, numero)
            SELECT prestador, '2', serie, numero FROM dps_homologacao_livre;
        DELETE FROM dps_homologacao_livre;
        CREATE TABLE IF NOT EXISTS emissao_operacao (
            prestador TEXT NOT NULL, protocolo TEXT NOT NULL, solicitacao TEXT NOT NULL,
            dps TEXT NOT NULL, situacao TEXT NOT NULL, resultado TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (prestador, protocolo), UNIQUE (prestador, dps)
        );
        CREATE INDEX IF NOT EXISTS pendente_tomador_ativo ON pendente
            (prestador, CASE WHEN json_valid(meta) THEN json_extract(meta, '$.tomador') END)
            WHERE situacao IN ('fila','lote');
        CREATE TABLE IF NOT EXISTS lote (
            prestador TEXT NOT NULL, id TEXT NOT NULL, documento TEXT NOT NULL,
            revisao INTEGER NOT NULL, PRIMARY KEY (prestador, id)
        );
        CREATE TABLE IF NOT EXISTS lote_tentativa (
            id INTEGER PRIMARY KEY, prestador TEXT NOT NULL, lote TEXT NOT NULL, linha TEXT NOT NULL,
            ambiente TEXT NOT NULL, competencia TEXT NOT NULL, estado TEXT NOT NULL, resultado TEXT NOT NULL,
            criado TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );
        CREATE TABLE IF NOT EXISTS lote_execucao (
            prestador TEXT NOT NULL, id TEXT NOT NULL, origem TEXT NOT NULL,
            criado TEXT NOT NULL, ambiente TEXT NOT NULL,
            PRIMARY KEY (prestador, id)
        );
        CREATE TABLE IF NOT EXISTS lote_execucao_fim (
            prestador TEXT NOT NULL, id TEXT NOT NULL, criado TEXT NOT NULL,
            PRIMARY KEY (prestador, id)
        );
        CREATE TABLE IF NOT EXISTS lote_reserva (
            prestador TEXT NOT NULL, tomador TEXT NOT NULL, lote TEXT NOT NULL,
            PRIMARY KEY (prestador, tomador)
        );
        CREATE INDEX IF NOT EXISTS lote_reserva_execucao ON lote_reserva (prestador, lote);
        CREATE TABLE IF NOT EXISTS lote_envio (
            prestador TEXT NOT NULL, lote TEXT NOT NULL, linha TEXT NOT NULL,
            ambiente TEXT NOT NULL, competencia TEXT NOT NULL, estado TEXT NOT NULL,
            resultado TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (prestador, lote, linha, ambiente, competencia)
        );
        CREATE TABLE IF NOT EXISTS subst_pendente (
            prestador    TEXT NOT NULL,
            chave_antiga TEXT NOT NULL,
            chave_nova   TEXT NOT NULL,
            criado       TEXT NOT NULL,
            erro         TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (prestador, chave_antiga)
        );
        CREATE TABLE IF NOT EXISTS lote_envio_servico (
            prestador TEXT NOT NULL, tomador TEXT NOT NULL, servico TEXT NOT NULL,
            competencia TEXT NOT NULL, ambiente TEXT NOT NULL, lote TEXT NOT NULL, linha TEXT NOT NULL,
            PRIMARY KEY (prestador, tomador, servico, competencia, ambiente)
        );
        -- Pagamentos, ver pagamentos.rs. A conta de pagamento (receber_grupo) é de um cliente: a de um
        -- serviço tem servico_nome (servico, o código, fica em branco se ele saiu do cadastro); a de
        -- controle, feita à mão, não. Com credito = 1 (e sem nome) não é conta: guarda o crédito do
        -- cliente. Cada linha de receber_conta é um lançamento. Valores em centavos; o saldo é
        -- calculado (valor menos os pagamentos não estornados), nunca guardado.
        CREATE TABLE IF NOT EXISTS receber_grupo (
            id INTEGER PRIMARY KEY,
            prestador TEXT NOT NULL,
            tomador TEXT NOT NULL DEFAULT '',
            tomador_nome TEXT NOT NULL DEFAULT '',
            servico TEXT NOT NULL DEFAULT '',
            servico_nome TEXT NOT NULL DEFAULT '',
            nome TEXT NOT NULL,
            credito INTEGER NOT NULL DEFAULT 0,
            criado_em TEXT NOT NULL,
            criado_por TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS receber_grupo_cliente ON receber_grupo (prestador, tomador);
        -- O índice que deixa cada serviço em uma conta só vem depois das bases antigas arrumadas
        -- (pagamentos::atualizar_tabelas). ambiente: o da nota vinculada ('1' produção, '2'
        -- homologação); em branco, sem nota, o lançamento vale nos dois. pendencia: por que a nota dele
        -- perdeu o efeito (pagamentos::PENDENCIAS); em branco, nenhuma. tipo: sem nota, saldo 'devedor'
        -- ou 'credito' de cliente (receber_pagamento.credito aponta o crédito que pagou). registro: no
        -- saldo devedor com mais de um vencimento, o id do primeiro lançamento dele (0: é ele mesmo). É
        -- sempre menor que o das outras partes: se ele sair, o número não volta a ser usado enquanto
        -- houver uma delas. tomador e servico (e os nomes) ficaram em receber_grupo: aqui só existem nos
        -- lançamentos anteriores a ele.
        CREATE TABLE IF NOT EXISTS receber_conta (
            id INTEGER PRIMARY KEY,
            prestador TEXT NOT NULL,
            tomador TEXT NOT NULL DEFAULT '',
            tomador_nome TEXT NOT NULL DEFAULT '',
            servico TEXT NOT NULL DEFAULT '',
            servico_nome TEXT NOT NULL DEFAULT '',
            descricao TEXT NOT NULL,
            referencia TEXT NOT NULL DEFAULT '',
            valor INTEGER NOT NULL CHECK (valor > 0),
            vencimento TEXT NOT NULL,
            origem TEXT NOT NULL,
            serie TEXT NOT NULL DEFAULT '',
            parcela INTEGER NOT NULL DEFAULT 0,
            parcelas INTEGER NOT NULL DEFAULT 0,
            nota_chave TEXT NOT NULL DEFAULT '',
            nota_numero TEXT NOT NULL DEFAULT '',
            observacao TEXT NOT NULL DEFAULT '',
            ambiente TEXT NOT NULL DEFAULT '',
            cancelada INTEGER NOT NULL DEFAULT 0,
            motivo_cancelamento TEXT NOT NULL DEFAULT '',
            criado_em TEXT NOT NULL,
            criado_por TEXT NOT NULL DEFAULT '',
            alterado_em TEXT NOT NULL DEFAULT '',
            pendencia TEXT NOT NULL DEFAULT '',
            pendencia_em TEXT NOT NULL DEFAULT '',
            tipo TEXT NOT NULL DEFAULT 'devedor',
            registro INTEGER NOT NULL DEFAULT 0
        );
        -- O pedido de pagamentos da nota que está sendo emitida (sai assim que ela tem resposta).
        CREATE TABLE IF NOT EXISTS receber_vinculo (
            prestador TEXT NOT NULL,
            protocolo TEXT NOT NULL,
            tomador TEXT NOT NULL,
            servico TEXT NOT NULL,
            ambiente TEXT NOT NULL,
            pedido TEXT NOT NULL,
            criado_em TEXT NOT NULL,
            PRIMARY KEY (prestador, protocolo)
        );
        CREATE INDEX IF NOT EXISTS receber_conta_vencimento
            ON receber_conta (prestador, cancelada, vencimento);
        -- Uma nota pode ter vários lançamentos (o recebido e um por agendamento).
        DROP INDEX IF EXISTS receber_conta_nota;
        CREATE INDEX IF NOT EXISTS receber_conta_da_nota
            ON receber_conta (prestador, nota_chave) WHERE nota_chave <> '';
        CREATE TABLE IF NOT EXISTS receber_pagamento (
            id INTEGER PRIMARY KEY,
            conta INTEGER NOT NULL REFERENCES receber_conta (id),
            prestador TEXT NOT NULL,
            data TEXT NOT NULL,
            forma TEXT NOT NULL,
            valor INTEGER NOT NULL CHECK (valor > 0),
            id_transacao TEXT NOT NULL DEFAULT '',
            observacao TEXT NOT NULL DEFAULT '',
            nota_chave TEXT NOT NULL DEFAULT '',
            nota_numero TEXT NOT NULL DEFAULT '',
            estornado INTEGER NOT NULL DEFAULT 0,
            estornado_em TEXT NOT NULL DEFAULT '',
            estornado_por TEXT NOT NULL DEFAULT '',
            motivo_estorno TEXT NOT NULL DEFAULT '',
            criado_em TEXT NOT NULL,
            criado_por TEXT NOT NULL DEFAULT '',
            credito INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS receber_pagamento_conta ON receber_pagamento (conta);
        CREATE INDEX IF NOT EXISTS receber_pagamento_nota
            ON receber_pagamento (prestador, nota_chave) WHERE nota_chave <> '';
        UPDATE pendente AS p SET situacao='lote'
        WHERE p.situacao='fila' AND EXISTS (
            SELECT 1 FROM lote_envio e
            WHERE e.prestador=p.prestador AND e.estado='fila'
                AND json_valid(e.resultado) AND e.resultado ->> '$.fila.id'=p.id
        );
        ",
    )?;
    preparar_contas_a_receber(con)
}

/// As tabelas de Pagamentos dos formatos anteriores. Ou tudo ou nada: uma queda no meio recomeça do
/// zero na próxima abertura.
fn preparar_contas_a_receber(con: &Connection) -> Res<()> {
    if !crate::pagamentos::tabelas_antigas(con)? {
        return Ok(());
    }
    con.execute_batch("SAVEPOINT contas_a_receber")?;
    let r = crate::pagamentos::atualizar_tabelas(con);
    con.execute_batch(if r.is_ok() {
        "RELEASE contas_a_receber"
    } else {
        "ROLLBACK TO contas_a_receber; RELEASE contas_a_receber"
    })?;
    r
}

/// Garante o arquivo do banco e o schema (uma vez por processo).
fn iniciar() -> Res<()> {
    if ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iniciado {
        return Ok(());
    }
    if let Some(pai) = caminho_db().parent() {
        fs::create_dir_all(pai)?;
    }
    let con = abrir_atual()?;
    criar_tabelas(&con)?;
    drop(con);
    ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iniciado = true;
    Ok(())
}

pub(crate) fn reiniciar_schema() {
    ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iniciado = false;
}

pub fn get_meta(chave: &str) -> Res<String> {
    get_meta_em(&conn()?, chave)
}

pub(crate) fn get_meta_em(con: &Connection, chave: &str) -> Res<String> {
    let v: Option<String> = con
        .query_row("SELECT valor FROM meta WHERE chave = ?1", [chave], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(v.unwrap_or_default())
}

pub fn set_meta(chave: &str, valor: &str) -> Res<()> {
    let con = conn()?;
    con.execute(
        "INSERT OR REPLACE INTO meta (chave, valor) VALUES (?1, ?2)",
        params![chave, valor],
    )?;
    Ok(())
}

// ------------------------------------------------------------------------------- //
// Configs (.ini lógicos)
// ------------------------------------------------------------------------------- //
/// O "arquivo" lógico. Chave GERENCIADA (dados do usuário): só o banco. Não gerenciada
/// (configs): lê o arquivo físico. Ausente em ambos: Ini VAZIO.
pub fn load_ini(caminho: &str, literal: bool) -> Res<Ini> {
    if gerenciado(caminho) {
        let con = conn()?;
        return carregar_ini(&con, &caminhos::chave_logica(caminho));
    }
    let p = caminhos::absoluto(caminho);
    if caminho.starts_with("configs/") {
        return Ini::de_arquivo(&p, literal);
    }
    caminhos::arquivo_usuario(|| Ini::de_arquivo(&p, literal))
}

pub(crate) fn carregar_ini(con: &Connection, chave: &str) -> Res<Ini> {
    let mut st = con.prepare("SELECT secao, opcao, valor FROM config WHERE arquivo = ?1")?;
    let linhas = st.query_map([chave], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut ini = Ini::novo();
    for linha in linhas {
        let (secao, opcao, valor): (String, String, String) = linha?;
        ini.por(&secao, &opcao, &valor);
    }
    Ok(ini)
}

pub(crate) fn revisao_tomador(con: &Connection, chave: &str) -> Res<Option<String>> {
    Ok(con.query_row(
        "SELECT CASE WHEN r.revisao IS NULL THEN 'legado' ELSE lower(hex(r.revisao)) END FROM arquivo a
         LEFT JOIN revisao_tomador r ON r.arquivo = a.nome WHERE a.nome = ?1",
        [chave],
        |r| r.get(0),
    ).optional()?)
}

pub(crate) fn ler_tomador_versionado(caminho: &str) -> Res<Option<(Ini, String)>> {
    let chave = caminhos::chave_logica(caminho);
    let mut con = conn()?;
    let tx = con.transaction()?;
    let Some(revisao) = revisao_tomador(&tx, &chave)? else { return Ok(None) };
    Ok(Some((carregar_ini(&tx, &chave)?, revisao)))
}

#[cfg(feature = "servidor")]
pub(crate) fn gravar_tomador_versionado(
    caminho: &str,
    ini: &Ini,
    esperada: Option<&str>,
    autorizar: impl FnOnce(&Connection) -> Res<()>,
) -> Res<String> {
    let chave = caminhos::chave_logica(caminho);
    let inicio = std::time::Instant::now();
    let mut con = conn()?;
    let pool_us = inicio.elapsed().as_micros();
    let inicio = std::time::Instant::now();
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    autorizar(&tx)?;
    let nova = gravar_tomador_em(&tx, &chave, ini, esperada)?;
    let transacao_us = inicio.elapsed().as_micros();
    let commit = std::time::Instant::now();
    tx.commit()?;
    crate::servidor::debug(format_args!(
        "banco=sqlcipher conexao={} fase=gravacao pool_us={pool_us} transacao_us={transacao_us} commit_us={}",
        crate::contexto_cliente::atual(), commit.elapsed().as_micros()
    ));
    Ok(nova)
}

pub(crate) fn conferir_revisao_tomador(
    con: &Connection, chave: &str, esperada: Option<&str>,
) -> Res<()> {
    if revisao_tomador(con, chave)?.as_deref() != esperada {
        return Err(Erro::novo(
            "ConflitoDeRevisao",
            "Este cadastro mudou desde que você o abriu. Abra a versão atual antes de continuar.",
        ));
    }
    Ok(())
}

pub(crate) fn gravar_tomador_em(
    con: &Connection, chave: &str, ini: &Ini, esperada: Option<&str>,
) -> Res<String> {
    conferir_revisao_tomador(con, chave, esperada)?;
    gravar_ini(con, chave, ini)?;
    revisao_tomador(con, chave)?
        .ok_or_else(|| Erro::runtime("Revisão do cadastro indisponível."))
}

pub(crate) fn excluir_tomador_versionado(
    cadastro: &str,
    diretorio: &str,
    grupos: &str,
    documento: &str,
    esperada: &str,
    autorizar: impl FnOnce(&Connection) -> Res<()>,
) -> Res<()> {
    let mut con = conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    autorizar(&tx)?;
    if revisao_tomador(&tx, &caminhos::chave_logica(cadastro))?.as_deref() != Some(esperada) {
        return Err(Erro::novo(
            "ConflitoDeRevisao",
            "Este cadastro mudou desde que você o abriu. Confira a versão atual antes de excluir.",
        ));
    }
    delete_prefix_em(&tx, diretorio)?;
    tx.execute(
        "DELETE FROM config WHERE arquivo = ?1 AND secao = 'membros' AND opcao = ?2",
        params![caminhos::chave_logica(grupos), documento],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn exists_ini(caminho: &str) -> Res<bool> {
    if gerenciado(caminho) {
        let con = conn()?;
        let achou: Option<i64> = con
            .query_row(
                "SELECT 1 FROM arquivo WHERE nome = ?1",
                [caminhos::chave_logica(caminho)],
                |r| r.get(0),
            )
            .optional()?;
        return Ok(achou.is_some());
    }
    caminhos::arquivo_usuario(|| Ok(caminhos::absoluto(caminho).exists()))
}

/// Lê os INIs de um diretório lógico em uma única consulta, incluindo os vazios.
pub(crate) fn load_inis(caminho: &str) -> Res<std::collections::BTreeMap<String, Ini>> {
    let con = conn()?;
    let mut st = con.prepare(
        "SELECT a.nome, c.secao, c.opcao, c.valor FROM arquivo a
         LEFT JOIN config c ON c.arquivo = a.nome
         WHERE a.nome LIKE ?1 ESCAPE '\\' ORDER BY a.nome",
    )?;
    let mut linhas = st.query([like(&format!("{}%", prefixo(caminho)))])?;
    let mut arquivos = std::collections::BTreeMap::<String, Ini>::new();
    while let Some(r) = linhas.next()? {
        let ini = arquivos.entry(r.get(0)?).or_insert_with(Ini::novo);
        if let Some(secao) = r.get::<_, Option<String>>(1)? {
            ini.por(&secao, &r.get::<_, String>(2)?, &r.get::<_, String>(3)?);
        }
    }
    Ok(arquivos)
}

/// Grava o Ini: no BANCO (chaves gerenciadas) ou no arquivo (demais).
pub fn save_ini(caminho: &str, ini: &Ini) -> Res<()> {
    if !gerenciado(caminho) {
        let p = caminhos::absoluto(caminho);
        return caminhos::arquivo_usuario(|| {
            if let Some(pai) = p.parent() {
                fs::create_dir_all(pai)?;
            }
            fs::write(&p, ini.para_texto())?;
            Ok(())
        });
    }
    let chave = caminhos::chave_logica(caminho);
    let mut con = conn()?;
    let tx = con.transaction()?;
    gravar_ini(&tx, &chave, ini)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn gravar_ini(con: &Connection, chave: &str, ini: &Ini) -> Res<()> {
    con.execute(
        "INSERT OR REPLACE INTO arquivo (nome) VALUES (?1)",
        [chave],
    )?;
    con.execute("DELETE FROM config WHERE arquivo = ?1", [chave])?;
    let mut inserir = con.prepare(
        "INSERT OR REPLACE INTO config (arquivo, secao, opcao, valor) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for secao in ini.secoes() {
        for (opcao, valor) in ini.itens(secao) {
            inserir.execute(params![chave, secao, opcao, valor.trim()])?;
        }
    }
    Ok(())
}

pub(crate) fn delete_ini_em(con: &Connection, caminho: &str) -> Res<()> {
    let chave = caminhos::chave_logica(caminho);
    con.execute("DELETE FROM config WHERE arquivo = ?1", [&chave])?;
    con.execute("DELETE FROM arquivo WHERE nome = ?1", [&chave])?;
    Ok(())
}

/// Escapa % e _ literais do CAMINHO (o % final do chamador continua curinga).
fn like(padrao: &str) -> String {
    let (corpo, curinga) = match padrao.strip_suffix('%') {
        Some(c) => (c, "%"),
        None => (padrao, ""),
    };
    format!(
        "{}{}",
        corpo
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_"),
        curinga
    )
}

fn prefixo(caminho: &str) -> String {
    format!("{}/", caminhos::chave_logica(caminho).trim_end_matches('/'))
}

/// Remove TODAS as chaves (configs e contadores) sob um diretório lógico — usado ao excluir
/// prestador/cliente.
pub fn delete_prefix(caminho: &str) -> Res<()> {
    let mut con = conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    delete_prefix_em(&tx, caminho)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn delete_prefix_em(con: &Connection, caminho: &str) -> Res<()> {
    let padrao = like(&format!("{}%", prefixo(caminho)));
    con.execute(
        "DELETE FROM config WHERE arquivo LIKE ?1 ESCAPE '\\'",
        [&padrao],
    )?;
    con.execute(
        "DELETE FROM arquivo WHERE nome LIKE ?1 ESCAPE '\\'",
        [&padrao],
    )?;
    con.execute(
        "DELETE FROM contador WHERE arquivo LIKE ?1 ESCAPE '\\'",
        [&padrao],
    )?;
    Ok(())
}

/// Move todas as chaves (configs e contadores) de um diretório lógico para outro — usado
/// quando o documento do cliente é editado (a chave muda de nome).
pub fn rename_prefix(antigo: &str, novo: &str) -> Res<()> {
    let mut con = conn()?;
    let tx = con.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    rename_prefix_em(&tx, antigo, novo)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn rename_prefix_em(con: &Connection, antigo: &str, novo: &str) -> Res<()> {
    let (op, np) = (prefixo(antigo), prefixo(novo));
    if op == np {
        return Ok(());
    }
    for (tabela, coluna) in [
        ("arquivo", "nome"),
        ("config", "arquivo"),
        ("contador", "arquivo"),
    ] {
        let chaves: Vec<String> = {
            let mut st = con.prepare(&format!(
                "SELECT DISTINCT {coluna} FROM {tabela} WHERE {coluna} LIKE ?1 ESCAPE '\\'"
            ))?;
            let linhas = st.query_map([like(&format!("{op}%"))], |r| r.get::<_, String>(0))?;
            linhas.collect::<Result<_, _>>()?
        };
        for antiga in chaves {
            con.execute(
                &format!("UPDATE {tabela} SET {coluna} = ?1 WHERE {coluna} = ?2"),
                params![format!("{np}{}", &antiga[op.len()..]), antiga],
            )?;
        }
    }
    Ok(())
}

/// Chaves gerenciadas sob um diretório lógico, opcionalmente filtradas por sufixo
/// (ex.: sufixo "config_tomador.ini" lista os clientes cadastrados).
pub fn list_keys(caminho: &str, sufixo: &str) -> Res<Vec<String>> {
    let con = conn()?;
    let mut st =
        con.prepare("SELECT nome FROM arquivo WHERE nome LIKE ?1 ESCAPE '\\' ORDER BY nome")?;
    let linhas = st.query_map([like(&format!("{}%", prefixo(caminho)))], |r| {
        r.get::<_, String>(0)
    })?;
    let mut out = Vec::new();
    for l in linhas {
        let k = l?;
        if sufixo.is_empty() || k.ends_with(sufixo) {
            out.push(k);
        }
    }
    Ok(out)
}

/// [(chave lógica, valor)] de UMA opção, para TODOS os .ini sob o prefixo que terminem em
/// `sufixo` — numa única consulta (em ordem de chave).
pub fn read_option_many(
    caminho: &str,
    sufixo: &str,
    secao: &str,
    opcao: &str,
) -> Res<Vec<(String, String)>> {
    let con = conn()?;
    let mut st = con.prepare(
        "SELECT arquivo, valor FROM config WHERE arquivo LIKE ?1 ESCAPE '\\' AND secao = ?2 \
         AND opcao = ?3 ORDER BY arquivo",
    )?;
    let linhas = st.query_map(
        params![like(&format!("{}%", prefixo(caminho))), secao, opcao],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )?;
    let mut out = Vec::new();
    for l in linhas {
        let (k, v) = l?;
        if sufixo.is_empty() || k.ends_with(sufixo) {
            out.push((k, v));
        }
    }
    Ok(out)
}

/// Retorna cada arquivo e, quando presente, o valor da opção pedida.
pub(crate) fn listar_com_opcao(
    con: &Connection,
    caminho: &str,
    sufixo: &str,
    secao: &str,
    opcao: &str,
) -> Res<Vec<(String, String)>> {
    let mut st = con.prepare(
        "SELECT a.nome, coalesce(c.valor, '') FROM arquivo a
         LEFT JOIN config c ON c.arquivo = a.nome AND c.secao = ?2 AND c.opcao = ?3
         WHERE a.nome LIKE ?1 ESCAPE '\\' ORDER BY a.nome",
    )?;
    let linhas = st.query_map(
        params![like(&format!("{}%", prefixo(caminho))), secao, opcao],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )?;
    let mut saida = Vec::new();
    for linha in linhas {
        let (chave, valor) = linha?;
        if chave.ends_with(sufixo) {
            saida.push((chave, valor));
        }
    }
    Ok(saida)
}

// ------------------------------------------------------------------------------- //
// Contadores de numeração
// ------------------------------------------------------------------------------- //
/// Valor do contador, ou None se ele ainda não existe no banco.
pub fn get_contador(caminho: &str) -> Res<Option<i64>> {
    get_contador_em(&conn()?, caminho)
}

pub(crate) fn get_contador_em(con: &Connection, caminho: &str) -> Res<Option<i64>> {
    let v: Option<String> = con
        .query_row(
            "SELECT valor FROM contador WHERE arquivo = ?1",
            [caminhos::chave_logica(caminho)],
            |r| r.get(0),
        )
        .optional()?;
    Ok(v.map(|s| {
        let s = s.trim();
        if s.is_empty() {
            0
        } else {
            s.parse::<i64>().unwrap_or(0)
        }
    }))
}

pub fn set_contador(caminho: &str, valor: i64) -> Res<()> {
    set_contador_em(&conn()?, caminho, valor)
}

pub(crate) fn set_contador_em(con: &Connection, caminho: &str, valor: i64) -> Res<()> {
    con.execute(
        "INSERT OR REPLACE INTO contador (arquivo, valor) VALUES (?1, ?2)",
        params![caminhos::chave_logica(caminho), valor.to_string()],
    )?;
    Ok(())
}

/// Reserva a numeração na mesma transação que guarda a DPS que a usa.
pub(crate) fn reservar_contador_em(con: &Connection, caminho: &str, valor: i64) -> Res<()> {
    con.execute(
        "INSERT INTO contador (arquivo, valor) VALUES (?1, ?2) \
         ON CONFLICT(arquivo) DO UPDATE SET valor=excluded.valor \
         WHERE CAST(contador.valor AS INTEGER) < CAST(excluded.valor AS INTEGER)",
        params![caminhos::chave_logica(caminho), valor.to_string()],
    )?;
    Ok(())
}

pub fn ensure_contador(caminho: &str, padrao: i64) -> Res<()> {
    conn()?.execute(
        "INSERT INTO contador (arquivo, valor) VALUES (?1, ?2) ON CONFLICT(arquivo) DO NOTHING",
        params![caminhos::chave_logica(caminho), padrao.to_string()],
    )?;
    Ok(())
}

// ------------------------------------------------------------------------------- //
// Backup / restauração
// ------------------------------------------------------------------------------- //
/// Troca database/dados.db pelo arquivo `novo` de uma vez. Outra conexão aberta neste instante
/// impede a troca no Windows — tenta de novo por alguns segundos antes de desistir.
pub fn substituir_banco(novo: &Path) -> Res<()> {
    let db = caminho_db();
    for tentativa in 0..25 {
        match fs::rename(novo, &db) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && tentativa < 24 => {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Escreve uma cópia cifrada e consistente do dados.db. Arquivos pequenos são copiados sob
/// trava; acima da região de travas do SQLite usa-se um snapshot pela API de backup.
pub(crate) const REGIAO_TRAVA_SQLITE: u64 = 1 << 30;

/// Cópia pela API SQLite: não lê a região de travas do Windows como um arquivo comum.
pub(crate) fn copiar_paginas(origem: &Connection, destino: &mut Connection) -> Res<()> {
    origem.execute_batch("BEGIN")?;
    let resultado = (|| -> Res<()> {
        origem.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })?;
        let copia = Backup::new(origem, destino)?;
        match copia.step(-1)? {
            StepResult::Done => Ok(()),
            _ => Err(Erro::runtime(
                "O banco está ocupado e a cópia não foi concluída.",
            )),
        }
    })();
    let _ = origem.execute_batch("ROLLBACK");
    resultado
}

pub(crate) struct ArquivoCopia(pub PathBuf);
impl ArquivoCopia {
    pub(crate) fn novo(prefixo: &str) -> Res<Self> {
        let pasta = caminho_db().with_file_name(".copias");
        fs::create_dir_all(&pasta)?;
        let nome = format!(
            "{prefixo}_{}_{}.db",
            std::process::id(),
            hex::encode(crate::chaves::aleatorio(12))
        );
        Ok(Self(pasta.join(nome)))
    }
}
impl Drop for ArquivoCopia {
    fn drop(&mut self) {
        for s in ["", "-journal", "-wal", "-shm"] {
            let mut p = self.0.as_os_str().to_os_string();
            p.push(s);
            let _ = fs::remove_file(PathBuf::from(p));
        }
    }
}

pub fn gravar_copia(saida: &mut dyn Write) -> Res<u64> {
    let con = conn()?;
    con.execute_batch("BEGIN IMMEDIATE")?;
    if fs::metadata(caminho_db())?.len() > REGIAO_TRAVA_SQLITE {
        con.execute_batch("ROLLBACK")?;
        let copia = ArquivoCopia::novo("dados")?;
        let (chave, sal) = chave_atual().ok_or_else(|| Erro::trancado("O banco está trancado."))?;
        {
            let mut destino = abrir(&copia.0, &chave, &sal)?;
            copiar_paginas(&con, &mut destino)?;
        }
        return Ok(std::io::copy(&mut fs::File::open(&copia.0)?, saida)?);
    }
    let resultado = (|| -> Res<u64> {
        let mut f = fs::File::open(caminho_db())?;
        Ok(std::io::copy(&mut f, saida)?)
    })();
    let _ = con.execute_batch("ROLLBACK");
    resultado
}

/// (chave, sal) que abrem uma cópia do dados.db: a desta instalação, se a cópia é dela; senão
/// a que sai da senha mestra informada.
pub fn chave_do_backup(caminho: &Path, senha_mestra: &str) -> Res<(Vec<u8>, Vec<u8>)> {
    let sal = sal_do_arquivo(Some(caminho));
    if let Some((chave, _)) = chave_atual() {
        if chave_abre(caminho, &chave, Some(&sal)) {
            return Ok((chave, sal));
        }
    }
    if !senha_mestra.is_empty() {
        let chave = crate::chaves::chave_da_mestra(senha_mestra, &sal)?;
        if chave_abre(caminho, &chave, Some(&sal)) {
            return Ok((chave, sal));
        }
        return Err(Erro::senha_mestra(
            "Senha mestra incorreta para este backup.",
        ));
    }
    Err(Erro::senha_mestra(
        "Este backup é de outro banco (outra instalação ou anterior à troca da senha \
         mestra). Informe a SENHA MESTRA dele para restaurar.",
    ))
}

/// Confere se o arquivo é uma cópia do dados.db deste programa.
pub fn validar_banco(caminho: &Path, senha_mestra: &str) -> Res<()> {
    if cabecalho(caminho).len() < 16 {
        return Err(Erro::valor("O arquivo está vazio ou não pôde ser lido."));
    }
    let (chave, sal) = chave_do_backup(caminho, senha_mestra)?;
    let con = abrir(caminho, &chave, &sal)?;
    let mut st = con.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
    let nomes: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    if !TABELAS_BACKUP.iter().all(|t| nomes.iter().any(|n| n == t)) {
        return Err(Erro::valor(
            "O arquivo não parece ser um backup do banco deste aplicativo \
             (tabelas esperadas ausentes).",
        ));
    }
    Ok(())
}

/// Troca os DADOS do banco pelos de uma cópia do dados.db (a que vem dentro do .zip de backup).
///
/// O ACESSO continua sendo o desta instalação: a SENHA MESTRA e o usuário MASTER atuais são
/// mantidos — o master que veio no backup é descartado. Os demais usuários passam a ser os do
/// backup, com as senhas deles. `senha_mestra` é a do BACKUP e só é precisa para ABRIR um
/// backup de outro banco. A chave do banco de notas que vale depois é a DESTA instalação.
///
/// O banco novo é montado num arquivo à parte, já cifrado com a chave atual, e trocado de uma
/// vez: falhando antes da troca, nada muda. O processo deve REINICIAR em seguida.
pub fn restaurar_de(origem: &Path, senha_mestra: &str) -> Res<()> {
    crate::backup::restaurar_banco_dados(origem, senha_mestra)
}

pub(crate) fn preparar_restauracao(
    origem: &Path,
    senha_mestra: &str,
    novo: &Path,
    acesso: &Path,
    chave_notas_nova: Option<&[u8]>,
) -> Res<()> {
    if caminhos::normalizar(origem) == caminhos::normalizar(&caminho_db()) {
        return Err(Erro::valor(
            "Este arquivo já é o banco em uso por esta instalação. Escolha um arquivo de backup.",
        ));
    }
    let Some((chave, sal)) = chave_atual() else {
        return Err(Erro::trancado("Só um usuário logado restaura um backup."));
    };
    validar_banco(origem, senha_mestra)?;
    let chave_notas = match chave_notas_nova {
        Some(chave) => hex::encode(chave),
        None => get_meta(META_CHAVE_NOTAS)?,
    };
    let permissoes = get_meta(crate::permissoes::META)?;
    let doacao_atual = get_meta(crate::doacao::META)?;
    let copia = ArquivoCopia::novo("dados-origem")?;
    fs::copy(origem, &copia.0)?;
    let (chave_b, sal_b) = chave_do_backup(&copia.0, senha_mestra)?;
    {
        let fonte = abrir(&copia.0, &chave_b, &sal_b)?;
        crate::chaves::exportar(&fonte, novo, &chave, &sal)?;
    }
    {
        let mut con = abrir(&novo, &chave, &sal)?;
        criar_tabelas(&con)?;
        crate::usuarios::levar_master_para(&mut con)?;
        crate::chaves::reembrulhar(&mut con, &chave)?;
        if permissoes.is_empty() {
            con.execute("DELETE FROM meta WHERE chave = ?1", [crate::permissoes::META])?;
        } else {
            con.execute(
                "INSERT OR REPLACE INTO meta (chave, valor) VALUES (?1, ?2)",
                params![crate::permissoes::META, permissoes],
            )?;
        }
        if chave_notas.is_empty() {
            con.execute("DELETE FROM meta WHERE chave = ?1", [META_CHAVE_NOTAS])?;
        } else {
            con.execute(
                "INSERT OR REPLACE INTO meta (chave, valor) VALUES (?1, ?2)",
                params![META_CHAVE_NOTAS, chave_notas],
            )?;
        }
        // A janela da primeira nota de produção, já vista nesta instalação, não volta por causa de
        // um backup feito antes dela.
        let doacao_backup = get_meta_em(&con, crate::doacao::META)?;
        if let Some(junto) = crate::doacao::juntar_na_restauracao(&doacao_atual, &doacao_backup) {
            con.execute(
                "INSERT OR REPLACE INTO meta (chave, valor) VALUES (?1, ?2)",
                params![crate::doacao::META, junto],
            )?;
        }
        crate::chaves::preparar_arquivo_acesso(&con, acesso)?;
    }
    fs::OpenOptions::new().write(true).open(novo)?.sync_all()?;
    Ok(())
}

pub(crate) fn preparar_com_chave_notas(novo: &Path, chave_notas: &[u8]) -> Res<()> {
    let (chave, sal) = chave_atual().ok_or_else(|| Erro::trancado("O banco está trancado."))?;
    {
        let mut destino = abrir(novo, &chave, &sal)?;
        copiar_paginas(&conn()?, &mut destino)?;
        destino.execute(
            "INSERT OR REPLACE INTO meta (chave, valor) VALUES (?1, ?2)",
            params![META_CHAVE_NOTAS, hex::encode(chave_notas)],
        )?;
    }
    fs::OpenOptions::new().write(true).open(novo)?.sync_all()?;
    Ok(())
}

/// Copia o arquivo escolhido pelo operador usando o token dele. A troca da base
/// usa uma cópia privada, inclusive quando a origem está em outro volume.
pub(crate) fn restaurar_externo(origem: &Path, senha_mestra: &str) -> Res<()> {
    if caminhos::normalizar(origem) == caminhos::normalizar(&caminho_db()) {
        return Err(Erro::valor("Escolha um arquivo de backup."));
    }
    let mut fonte = caminhos::arquivo_usuario(|| fs::File::open(origem))?;
    let nome = format!("dados-restauracao-{}.db", hex::encode(crate::chaves::aleatorio(16)));
    let caminho = caminho_db().with_file_name(nome);
    let mut copia = fs::OpenOptions::new().write(true).create_new(true).open(&caminho)?;
    let copiou = std::io::copy(&mut fonte, &mut copia);
    drop(copia);
    let resultado = copiou.map_err(Erro::from).and_then(|_| restaurar_de(&caminho, senha_mestra));
    let _ = fs::remove_file(&caminho);
    let _ = fs::remove_file(caminho.with_extension("db-journal"));
    resultado
}
