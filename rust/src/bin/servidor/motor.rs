//! O motor do servidor: serve os computadores, atende os pedidos do painel e, se ligado, o
//! painel web. É o mesmo no serviço do Windows e no Linux (contêiner).
//!
//! Sem database configurado, ele fica de pé esperando a configuração. Se o database ou a porta
//! falharem, registra o motivo, avisa o painel e tenta de novo sozinho. Mudanças de database,
//! porta ou painel web encerram o motor pedindo reinício: o serviço do Windows volta pelas ações
//! de recuperação, e o contêiner, pela política de reinício.
use std::{
    error::Error,
    io,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use nucleo::servidor_computadores::{ControleComputadores, Situacao as SituacaoPc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::watch;

use super::{
    acesso::Acesso,
    config::{self, Config},
};

const NOVA_TENTATIVA: Duration = Duration::from_secs(15);

/// Como o motor terminou.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Fim {
    /// Pedido de parada (serviço parado, `docker stop`).
    Encerrado,
    /// A configuração mudou: o motor precisa partir de novo.
    Reiniciar,
}

/// O que o serviço está fazendo, para o painel mostrar.
#[derive(Clone)]
struct Situacao {
    fase: &'static str,
    mensagem: String,
    desde: i64,
}

pub(super) fn agora() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[derive(Clone)]
struct Painel(Arc<Mutex<Situacao>>);

impl Painel {
    fn definir(&self, fase: &'static str, mensagem: impl Into<String>) {
        let mut situacao = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if situacao.fase != fase {
            situacao.desde = agora();
        }
        situacao.fase = fase;
        situacao.mensagem = mensagem.into();
    }

    fn json(&self) -> Value {
        let situacao = self.0.lock().unwrap_or_else(PoisonError::into_inner).clone();
        json!({"fase": situacao.fase, "mensagem": situacao.mensagem, "desde": situacao.desde})
    }
}

/// O que o painel (local ou web) usa do motor em execução.
pub(super) struct Motor {
    controle: Arc<ControleComputadores>,
    acesso: Mutex<Acesso>,
    painel: Painel,
    porta: u16,
    reinicio: watch::Sender<bool>,
    /// Um pedido de cada vez: o painel local e o web usam o mesmo contexto do núcleo.
    vez: Mutex<()>,
}

impl Motor {
    /// Atende um pedido do painel (o mesmo formato do canal administrativo), na sua vez.
    pub(super) fn despachar(&self, linha: &str) -> Value {
        let _vez = self.vez.lock().unwrap_or_else(PoisonError::into_inner);
        despachar(&self.controle, &self.acesso, &self.painel, self.porta, linha)
    }

    /// Como `despachar`, mas desiste se outro pedido estiver em andamento (a consulta de
    /// situação de cada segundo não espera uma operação demorada).
    pub(super) fn tentar(&self, pedido: &Value) -> Option<Value> {
        let _vez = self.vez.try_lock().ok()?;
        Some(despachar(&self.controle, &self.acesso, &self.painel, self.porta, &pedido.to_string()))
    }

    pub(super) fn pedir(&self, pedido: &Value) -> Value {
        self.despachar(&pedido.to_string())
    }

    /// Para a ponte do Baiacu Web: o código de acesso, o sha256 do certificado da porta dos
    /// computadores e a porta. Lidos a cada conexão (o código pode ter sido trocado no painel).
    pub(super) fn credencial_da_ponte(&self) -> (String, [u8; 32], u16) {
        let (codigo, certificado) = self.acesso.lock().unwrap_or_else(PoisonError::into_inner).credencial_local();
        (codigo, certificado, self.porta)
    }

    /// Encerra o motor pedindo reinício, um instante depois (a resposta de quem pediu sai antes).
    pub(super) fn reiniciar(&self) {
        let reinicio = self.reinicio.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            reinicio.send_replace(true);
        });
    }

    pub(super) fn situacao(&self) -> Value {
        self.painel.json()
    }
}

/// Roda o motor até o pedido de parada ou de reinício. `preparar` recebe o motor antes de servir
/// (o serviço do Windows abre o canal administrativo nele); `pronto` avisa que a partida terminou.
pub(super) fn rodar(
    mut encerramento: watch::Receiver<bool>,
    preparar: impl FnOnce(&Arc<Motor>) -> io::Result<()>,
    pronto: impl FnOnce() -> io::Result<()>,
) -> Result<Fim, Box<dyn Error>> {
    nucleo::registro::registrar_panicos();
    let dados = config::dados()?;
    if !dados.is_dir() {
        #[cfg(windows)]
        return Err(io::Error::other(
            "A pasta de dados do servidor não existe. Reinstale o Baiacu NFS-e Server.",
        )
        .into());
        #[cfg(not(windows))]
        std::fs::create_dir_all(&dados)?;
    }
    let configuracao = Config::ler()?;
    nucleo::servidor_regras::carregar(dados.join("regras.json"));
    let controle = Arc::new(ControleComputadores::abrir(dados.join("computadores.json"), false)?);
    let acesso = Acesso::abrir(dados.join("acesso.json"), configuracao.porta)?;
    let tls = acesso.tls()?;
    let web = configuracao.painel_web();
    let cliente_web = configuracao.cliente_web();
    // A porta WEB abre para o Painel Servidor, para o Baiacu Cliente WEB ou para os dois.
    let tls_web = configuracao.porta_web_aberta().then(|| acesso.tls_web(&dados));
    let rotacao = acesso.observar();
    let painel = Painel(Arc::new(Mutex::new(Situacao {
        fase: "iniciando",
        mensagem: "Iniciando o servidor.".into(),
        desde: agora(),
    })));
    let (reinicio, mut pedido_de_reinicio) = watch::channel(false);
    let motor = Arc::new(Motor {
        controle: Arc::clone(&controle),
        acesso: Mutex::new(acesso),
        painel: painel.clone(),
        porta: configuracao.porta,
        reinicio,
        vez: Mutex::new(()),
    });
    preparar(&motor)?;
    pronto()?;
    nucleo::registro::info("servidor", "servico=em_execucao");
    super::relogio::iniciar();
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(async {
            if let Some(raiz) = &configuracao.raiz {
                nucleo::caminhos::definir_raiz(raiz);
            }
            // Os arquivos que os computadores, os navegadores e o painel buscam por ficha.
            nucleo::servidor_transferencias::definir_pasta(dados.join("transferencias"));
            #[cfg(target_os = "linux")]
            if let Err(e) = super::terminal::iniciar_escuta(&dados, Arc::clone(&motor)) {
                nucleo::registro::erro("servidor", &format!("painel_terminal=falhou {e}"));
            }

            match tls_web {
                Some(Ok(tls_web)) => {
                    let motor = Arc::clone(&motor);
                    tokio::spawn(async move {
                        if let Err(erro) = super::web::servir(motor, web, cliente_web, tls_web).await {
                            nucleo::registro::erro("servidor", &format!("painel_web=falhou {erro}"));
                        }
                    });
                }
                Some(Err(erro)) => {
                    nucleo::registro::erro("servidor", &format!("painel_web=falhou {erro}"));
                    // Os painéis mostram que a porta WEB não subiu, e por quê.
                    super::web::anotar_escuta(Some(Err(format!("A porta WEB não foi iniciada: {erro}"))));
                }
                None => {}
            }
            let parar = async {
                tokio::select! {
                    _ = encerramento.wait_for(|parar| *parar) => Fim::Encerrado,
                    _ = pedido_de_reinicio.wait_for(|pedido| *pedido) => Fim::Reiniciar,
                }
            };
            tokio::pin!(parar);
            if configuracao.raiz.is_none() {
                painel.definir(
                    "aguardando_configuracao",
                    "Escolha ou crie um database nas configurações do servidor.",
                );
                return Ok(parar.await);
            }
            #[cfg(target_os = "linux")]
            if configuracao.conexao_pausada {
                painel.definir("pausado", "O servidor está pausado: os computadores não conseguem conectar.");
                return Ok(parar.await);
            }
            loop {
                painel.definir("iniciando", "Abrindo o database e a porta do servidor.");
                let tentativa = servir(
                    configuracao.porta,
                    tls.clone(),
                    rotacao.clone(),
                    Arc::clone(&controle),
                    &painel,
                );
                let falha = tokio::select! {
                    resultado = tentativa => match resultado {
                        Ok(()) => "O servidor parou de aceitar conexões.".to_owned(),
                        Err(erro) => erro.to_string(),
                    },
                    fim = &mut parar => return Ok(fim),
                };
                nucleo::registro::erro("servidor", &format!("Falha ao servir: {falha}"));
                painel.definir("falha", format!("{falha} Nova tentativa em 15 segundos."));
                tokio::select! {
                    _ = tokio::time::sleep(NOVA_TENTATIVA) => {}
                    fim = &mut parar => return Ok(fim),
                }
            }
        })
}

async fn servir(
    porta: u16,
    tls: openssl::ssl::SslAcceptor,
    codigo: watch::Receiver<[u8; 32]>,
    controle: Arc<ControleComputadores>,
    painel: &Painel,
) -> Result<(), Box<dyn Error>> {
    if nucleo::banco::estado() != "cifrado" {
        return Err(io::Error::other(format!(
            "O database não foi encontrado em {}.",
            nucleo::banco::caminho_db().display()
        ))
        .into());
    }
    let escuta = tokio::net::TcpListener::bind(("0.0.0.0", porta)).await.map_err(|erro| {
        if erro.kind() == io::ErrorKind::AddrInUse {
            io::Error::other(format!("A porta {porta} está em uso por outro programa."))
        } else {
            io::Error::other(format!("Não foi possível usar a porta {porta}: {erro}"))
        }
    })?;
    painel.definir("em_execucao", format!("Recebendo conexões na porta {porta}."));
    nucleo::registro::info("servidor", &format!("servico=ouvindo porta={porta}"));
    nucleo::servidor::servir_com_codigo_gerenciado(escuta, tls, codigo, None, controle).await
}

/// Pedidos do painel. As alterações levam `autorizacao`, a confirmação de nível 4 (ver
/// `nucleo::servidor_painel::autorizar`); as operações do database levam o login e a senha.
#[derive(Deserialize)]
#[serde(tag = "acao", rename_all = "snake_case")]
enum Acao {
    Listar {
        #[serde(default)]
        desde: u64,
    },
    Entrar { login: String, senha: String },
    Autorizar { login: String, senha: String },
    RedefinirMaster {
        senha_mestra: String,
        nova_senha: String,
        #[serde(default)]
        novo_login: String,
        #[serde(default)]
        novo_nome: String,
    },
    ConferirAutorizacao { #[serde(default)] autorizacao: String },
    DatabaseDisponivel,
    Codigo,
    GerarCodigo { #[serde(default)] autorizacao: String },
    Aprovacao { ativa: bool, #[serde(default)] autorizacao: String },
    Liberar { id: String, #[serde(default)] autorizacao: String },
    Bloquear { id: String, #[serde(default)] autorizacao: String },
    Excluir { id: String, #[serde(default)] autorizacao: String },
    DefinirRegras { regras: Value, #[serde(default)] autorizacao: String },
    Logs,
    ConfigurarLogs {
        max_mb: u64,
        dias: u32,
        mascarar: bool,
        /// Ausente (painel antigo): o nível em vigor continua.
        #[serde(default)]
        nivel: Option<String>,
        #[serde(default)]
        autorizacao: String,
    },
    ConferirNotas { login: String, senha: String },
    FazerBackup { login: String, senha: String, partes: Vec<String> },
    RestaurarBackup { login: String, senha: String, arquivo: String, senha_mestra: String, partes: Vec<String> },
    TrocarSenhaMestra { login: String, senha: String },
}

fn resposta<T: serde::Serialize>(resultado: nucleo::erro::Res<T>) -> Value {
    match resultado {
        Ok(valor) => json!({"ok": valor}),
        Err(erro) => json!({"erro": erro.msg, "tipo": erro.tipo}),
    }
}

/// Quem confirmou a alteração com a senha de nível 4.
fn confirmado(autorizacao: &str) -> Result<String, Value> {
    nucleo::servidor_painel::conferir_autorizacao(autorizacao)
        .map_err(|erro| json!({"erro": erro.msg, "tipo": erro.tipo}))
}

/// O backup vai primeiro para a pasta de dados do servidor (o serviço não grava fora dela); o
/// painel copia para onde o administrador escolheu (ou o navegador baixa) e apaga esta cópia.
fn fazer_backup(login: &str, senha: &str, partes: &[String]) -> Value {
    let destino = config::dados().map(|dados| {
        dados.join("backup").join(format!("backup-{}.zip", agora()))
    });
    let destino = match destino {
        Ok(destino) => destino,
        Err(erro) => return json!({"erro": erro.to_string()}),
    };
    if let Some(pasta) = destino.parent()
        && let Err(erro) = std::fs::create_dir_all(pasta)
    {
        return json!({"erro": format!("Não foi possível preparar a pasta do backup: {erro}")});
    }
    let resultado = nucleo::servidor_painel::fazer_backup(login, senha, partes, &destino);
    if resultado.is_ok() {
        painel_fez(login, "fez um backup do database".to_owned());
    }
    resposta(resultado)
}

/// O que mudou nas regras, como entra na lista de operações.
fn mudancas_de_regras(
    antes: &nucleo::servidor_regras::Regras,
    depois: &nucleo::servidor_regras::Regras,
) -> Vec<String> {
    let mut frases = Vec::new();
    if antes.ambiente_fixo != depois.ambiente_fixo {
        frases.push(if depois.ambiente_fixo {
            "fixou ambiente, série e número para todos os computadores"
        } else {
            "liberou ambiente, série e número em cada computador"
        }.to_owned());
    }
    if (&antes.cofre_ambientes, antes.cofre_automatico, antes.cofre_intervalo)
        != (&depois.cofre_ambientes, depois.cofre_automatico, depois.cofre_intervalo)
    {
        frases.push("alterou a sincronização automática do Cofre".to_owned());
    }
    if antes.sincronizacao_manual != depois.sincronizacao_manual {
        frases.push(if depois.sincronizacao_manual {
            "permitiu que os computadores sincronizem o Cofre"
        } else {
            "desativou a sincronização do Cofre pelos computadores"
        }.to_owned());
    }
    if antes.tolerancia_queda != depois.tolerancia_queda {
        frases.push(format!(
            "mudou a tolerância a quedas da conexão para {}",
            nucleo::servidor_regras::rotulo_tolerancia(depois.tolerancia_queda)
        ));
    }
    frases
}

/// Ações feitas no painel do servidor também entram na lista de operações, com quem confirmou.
pub(super) fn painel_fez(quem: &str, acao: String) {
    let quem = quem.trim().to_uppercase();
    nucleo::servidor_operacoes::registrar(&quem, "Painel do servidor", "", &acao, false);
    nucleo::registro::info("servidor", &format!("painel usuario={quem} acao={acao}"));
}

fn despachar(
    controle: &ControleComputadores,
    acesso: &Mutex<Acesso>,
    painel: &Painel,
    porta: u16,
    linha: &str,
) -> Value {
    let acao = match serde_json::from_str::<Acao>(linha) {
        Ok(acao) => acao,
        Err(_) => return json!({"erro": "Pedido desconhecido."}),
    };
    let mut desde = 0;
    // As alterações pedem a confirmação de nível 4 antes de qualquer coisa.
    let autorizacao = match &acao {
        Acao::GerarCodigo { autorizacao }
        | Acao::Aprovacao { autorizacao, .. }
        | Acao::Liberar { autorizacao, .. }
        | Acao::Bloquear { autorizacao, .. }
        | Acao::Excluir { autorizacao, .. }
        | Acao::DefinirRegras { autorizacao, .. }
        | Acao::ConfigurarLogs { autorizacao, .. } => Some(autorizacao.as_str()),
        _ => None,
    };
    let quem = match autorizacao.map(confirmado) {
        Some(Ok(quem)) => quem,
        Some(Err(erro)) => return erro,
        None => String::new(),
    };
    let resultado = match acao {
        Acao::Entrar { login, senha } => {
            let resultado = nucleo::servidor_painel::entrar(&login, &senha);
            // Um usuário com números ou símbolos pode ser a senha digitada no campo errado:
            // não vai para o log.
            let usuario = if nucleo::servidor_painel::login_digitado_valido(&login) {
                nucleo::usuarios::normalizar_login(&login)
            } else {
                "(inválido)".to_owned()
            };
            nucleo::registro::info(
                "servidor",
                &format!(
                    "painel=entrada usuario={usuario} resultado={}",
                    if resultado.is_ok() { "ok" } else { "recusada" }
                ),
            );
            return resposta(resultado);
        }
        Acao::Autorizar { login, senha } => {
            return resposta(nucleo::servidor_painel::autorizar(&login, &senha));
        }
        Acao::RedefinirMaster { senha_mestra, nova_senha, novo_login, novo_nome } => {
            let resultado = nucleo::servidor_painel::redefinir_master(
                &senha_mestra, &nova_senha, &novo_login, &novo_nome,
            );
            match &resultado {
                Ok(usuario) => painel_fez(
                    usuario["login"].as_str().unwrap_or_default(),
                    "redefiniu o usuário master com a senha mestra".to_owned(),
                ),
                Err(_) => nucleo::registro::aviso("servidor", "painel=redefinir_master recusado"),
            }
            return resposta(resultado);
        }
        Acao::ConferirAutorizacao { autorizacao } => {
            return match confirmado(&autorizacao) {
                Ok(quem) => json!({"ok": {"login": quem}}),
                Err(erro) => erro,
            };
        }
        Acao::DatabaseDisponivel => {
            return json!({"ok": nucleo::servidor_painel::database_disponivel()});
        }
        Acao::DefinirRegras { regras, .. } => {
            let antes = nucleo::servidor_regras::atuais();
            let resultado = nucleo::servidor_regras::definir(&regras);
            if let Ok(novas) = &resultado {
                for frase in mudancas_de_regras(&antes, novas) {
                    painel_fez(&quem, frase);
                }
            }
            return resposta(resultado.map(|r| r.json()));
        }
        Acao::Logs => return json!({"ok": nucleo::registro::situacao()}),
        Acao::ConfigurarLogs { max_mb, dias, mascarar, nivel, .. } => {
            let nivel = match nivel.as_deref().map(nucleo::registro::NivelLog::de) {
                Some(None) => {
                    return resposta::<serde_json::Value>(Err(nucleo::erro::Erro::valor(
                        "Nível do log inválido.",
                    )));
                }
                Some(Some(n)) => Some(n),
                None => None,
            };
            let resultado = nucleo::registro::configurar(max_mb, dias, mascarar, nivel);
            if resultado.is_ok() {
                painel_fez(&quem, "alterou a configuração dos logs".to_owned());
            }
            return resposta(resultado);
        }
        Acao::ConferirNotas { login, senha } => {
            let resultado = nucleo::servidor_painel::conferir_notas(&login, &senha);
            if resultado.is_ok() {
                painel_fez(&login, "conferiu o banco de notas".to_owned());
            }
            return resposta(resultado);
        }
        Acao::FazerBackup { login, senha, partes } => return fazer_backup(&login, &senha, &partes),
        // O painel reinicia o serviço logo depois: as sessões abertas usam a chave antiga.
        Acao::RestaurarBackup { login, senha, arquivo, senha_mestra, partes } => {
            let resultado = nucleo::servidor_painel::restaurar_backup(
                &login, &senha, &arquivo, &senha_mestra, &partes,
            );
            match &resultado {
                Ok(_) => {
                    nucleo::servidor_painel::esquecer_confirmacoes();
                    painel_fez(&login, "restaurou um backup do database".to_owned());
                }
                // O backup enviado pelo navegador continua no servidor para tentar de novo.
                Err(erro) => nucleo::registro::aviso(
                    "servidor",
                    &format!(
                        "painel usuario={} acao=restaurar_backup resultado=recusado motivo={}",
                        login.trim().to_uppercase(),
                        erro.msg
                    ),
                ),
            }
            return resposta(resultado);
        }
        Acao::TrocarSenhaMestra { login, senha } => {
            let resultado = nucleo::servidor_painel::trocar_senha_mestra(&login, &senha)
                .map(|nova| json!({"senha_mestra": nova}));
            if resultado.is_ok() {
                painel_fez(&login, "trocou a senha mestra do database".to_owned());
            }
            return resposta(resultado);
        }
        Acao::Codigo => {
            return json!({"ok": acesso.lock().unwrap_or_else(PoisonError::into_inner).convite()});
        }
        Acao::GerarCodigo { .. } => {
            let mut acesso = acesso.lock().unwrap_or_else(PoisonError::into_inner);
            return match acesso.girar_codigo() {
                Ok(codigo) => {
                    nucleo::registro::info("servidor", "codigo_acesso=gerado");
                    painel_fez(&quem, "gerou um novo código de acesso".to_owned());
                    json!({"ok": codigo})
                }
                Err(_) => json!({"erro": "Não foi possível salvar o novo código de acesso."}),
            };
        }
        Acao::Listar { desde: seq } => {
            desde = seq;
            Ok(())
        }
        Acao::Aprovacao { ativa, .. } => controle.definir_aprovacao(ativa).inspect(|()| {
            painel_fez(&quem, if ativa {
                "passou a pedir aprovação para computadores novos".to_owned()
            } else {
                "deixou de pedir aprovação para computadores novos".to_owned()
            });
        }),
        Acao::Liberar { id, .. } => {
            let nome = controle.nome(&id).unwrap_or_default();
            controle
                .alterar(&id, Some(SituacaoPc::Liberado))
                .inspect(|()| painel_fez(&quem, format!("liberou o computador {nome}")))
        }
        Acao::Bloquear { id, .. } => {
            let nome = controle.nome(&id).unwrap_or_default();
            controle
                .alterar(&id, Some(SituacaoPc::Bloqueado))
                .inspect(|()| painel_fez(&quem, format!("bloqueou o computador {nome}")))
        }
        Acao::Excluir { id, .. } => {
            let nome = controle.nome(&id).unwrap_or_default();
            controle
                .alterar(&id, None)
                .inspect(|()| painel_fez(&quem, format!("excluiu o computador {nome}")))
        }
    };
    match resultado.and_then(|()| controle.listar()) {
        Ok((aprovar, computadores)) => {
            let mut resposta = json!({
                "situacao": painel.json(),
                "porta": porta,
                "aprovar": aprovar,
                "computadores": computadores,
                "atividade": controle.painel_sessoes(),
                "regras": nucleo::servidor_regras::atuais().json(),
                "database_ok": nucleo::servidor_painel::database_disponivel(),
                // Onde o painel web escuta de verdade (ou por que não conseguiu).
                "painel_web_escuta": super::web::escuta_atual(),
                // Data e hora do computador do servidor: o aviso pronto, igual nos três painéis.
                "relogio": super::relogio::atual(),
            });
            let operacoes = nucleo::servidor_operacoes::desde(desde);
            resposta["operacoes"] = operacoes["operacoes"].clone();
            resposta["seq"] = operacoes["seq"].clone();
            json!({"ok": resposta})
        }
        Err(erro) => json!({"erro": erro.to_string()}),
    }
}
