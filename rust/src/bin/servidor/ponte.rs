//! Ponte entre o painel (Flutter) e o serviço. Roda com os direitos de administrador do painel.
//!
//! Cada linha da entrada é um pedido `{"id": n, "acao": ...}`; cada resposta sai numa linha
//! `{"id": n, "ok": ...}` ou `{"id": n, "erro": "...", "tipo": "..."}`. Pedidos longos podem
//! mandar `{"id": n, "progresso": ...}` antes da resposta.
//!
//! Com um database configurado, o painel só funciona depois de alguém entrar com um usuário do
//! database, e as alterações pedem a confirmação de nível 4 (o código que o serviço devolve
//! em `autorizar`). Sem database utilizável (primeira configuração, serviço parado ou database
//! que não abre), escolher ou criar um database e atualizar o servidor ficam livres: são o
//! caminho para recuperar o servidor, e quem abre o painel já é administrador do Windows.
use std::{
    error::Error,
    io::{self, BufRead, IsTerminal, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use serde::Deserialize;
use serde_json::{Value, json};
use windows_service::service::{ServiceAccess, ServiceState};

use super::{
    canal,
    config::{self, Config},
    database,
    windows::{self, Servico},
};

#[derive(Deserialize)]
struct Pedido {
    id: u64,
    #[serde(flatten)]
    acao: Acao,
}

#[derive(Deserialize)]
#[serde(tag = "acao", rename_all = "snake_case")]
enum Acao {
    Estado {
        #[serde(default)]
        desde: u64,
    },
    Entrar { login: String, senha: String },
    Sair,
    Autorizar { login: String, senha: String },
    RedefinirMaster {
        senha_mestra: String,
        nova_senha: String,
        #[serde(default)]
        novo_login: String,
        #[serde(default)]
        novo_nome: String,
    },
    Iniciar,
    InstalarServico,
    Parar { #[serde(default)] autorizacao: String },
    Reiniciar { #[serde(default)] autorizacao: String },
    SelecionarDatabase { pasta: PathBuf, #[serde(default)] autorizacao: String },
    CriarDatabase {
        nome: String,
        login: String,
        senha: String,
        confirma: String,
        /// Código de autorização da conta MASTER (2 letras ou números).
        #[serde(default)]
        codigo: String,
        /// Pasta onde o database novo é criado (a pasta `database` fica dentro dela). Sem
        /// ela, a pasta de dados do servidor em ProgramData.
        #[serde(default)]
        pasta: Option<PathBuf>,
        #[serde(default)]
        autorizacao: String,
    },
    Porta { porta: u16, #[serde(default)] autorizacao: String },
    /// Aba WEB, cartão Painel Servidor: liga ou desliga o painel pelo navegador e define o IP,
    /// a porta HTTPS (os mesmos do Baiacu Cliente WEB) e o caminho dele.
    PainelWeb {
        ativo: bool,
        #[serde(default)]
        endereco: String,
        porta: u16,
        #[serde(default)]
        caminho: Option<String>,
        #[serde(default)]
        autorizacao: String,
    },
    /// Aba WEB, cartão Baiacu Cliente WEB: liga ou desliga o Baiacu no navegador e define o
    /// caminho e o máximo de conexões.
    ClienteWeb {
        ativo: bool,
        limite: u16,
        caminho: String,
        #[serde(default)]
        autorizacao: String,
    },
    Codigo,
    GerarCodigo { #[serde(default)] autorizacao: String },
    Aprovacao { ativa: bool, #[serde(default)] autorizacao: String },
    // O número do pedido já se chama "id": o computador vai em "computador".
    Liberar { computador: String, #[serde(default)] autorizacao: String },
    Bloquear { computador: String, #[serde(default)] autorizacao: String },
    Excluir { computador: String, #[serde(default)] autorizacao: String },
    VerificarAtualizacao,
    Atualizar { versao: String, #[serde(default)] autorizacao: String },
    DefinirRegras { regras: Value, #[serde(default)] autorizacao: String },
    Logs,
    ConfigurarLogs {
        max_mb: u64,
        dias: u32,
        mascarar: bool,
        #[serde(default)]
        nivel: Option<String>,
        #[serde(default)]
        autorizacao: String,
    },
    ConferirNotas { login: String, senha: String },
    FazerBackup { login: String, senha: String, partes: Vec<String>, destino: PathBuf },
    RestaurarBackup { login: String, senha: String, arquivo: String, senha_mestra: String, partes: Vec<String> },
    TrocarSenhaMestra { login: String, senha: String },
    /// O que apareceu no painel e o que a pessoa fez nele (a trilha da tela).
    RegistrarTela { linhas: Vec<LinhaTela> },
}

#[derive(Deserialize)]
struct LinhaTela {
    #[serde(default)]
    nivel: String,
    msg: String,
}

/// Linhas aceitas num único pedido da trilha da tela.
const LIMITE_LINHAS_TELA: usize = 500;

/// Os logs do painel seguem o nível do serviço (que um computador cliente também pode mudar).
fn seguir_nivel_do_servico(situacao: &Value) {
    let Some(nivel) = situacao["nivel"].as_str().and_then(nucleo::registro::NivelLog::de) else {
        return;
    };
    if nivel != nucleo::registro::nivel() {
        let c = nucleo::registro::config();
        let _ = nucleo::registro::configurar(c.max_mb, c.dias, c.mascarar, Some(nivel));
    }
}

fn registrar_tela(linhas: &[LinhaTela]) {
    let quem = quem_entrou();
    for linha in linhas.iter().take(LIMITE_LINHAS_TELA) {
        let msg = linha.msg.replace(['\r', '\n'], " ");
        if msg.trim().is_empty() {
            continue;
        }
        let nivel = match linha.nivel.as_str() {
            "warning" => nucleo::registro::Nivel::Warning,
            "error" => nucleo::registro::Nivel::Error,
            _ => nucleo::registro::Nivel::Info,
        };
        let msg = if quem.is_empty() { msg } else { format!("[{quem}] {msg}") };
        nucleo::registro::registrar("painel.tela", nivel, &msg);
    }
    if linhas.len() > LIMITE_LINHAS_TELA {
        nucleo::registro::aviso(
            "painel.tela",
            &format!("{} linha(s) do mesmo pedido ficaram fora do log.", linhas.len() - LIMITE_LINHAS_TELA),
        );
    }
}

/// Uma operação demorada ocupa o canal do serviço: a consulta de estado de cada segundo não
/// mostra "ocupado" enquanto ela roda.
static OPERACAO_LONGA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct Longa;
impl Longa {
    fn comecar() -> Self {
        OPERACAO_LONGA.store(true, std::sync::atomic::Ordering::Relaxed);
        Self
    }
}
impl Drop for Longa {
    fn drop(&mut self) {
        OPERACAO_LONGA.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Erro com o tipo que o painel usa para decidir o que fazer (pedir a senha de nível 4 de
/// novo, voltar ao login).
#[derive(Debug)]
struct ErroTipado {
    tipo: String,
    mensagem: String,
}

impl std::fmt::Display for ErroTipado {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.mensagem)
    }
}

impl Error for ErroTipado {}

fn tipado(tipo: &str, mensagem: impl Into<String>) -> Box<dyn Error> {
    Box::new(ErroTipado { tipo: tipo.to_owned(), mensagem: mensagem.into() })
}

/// Quem entrou no painel (login, nome e nível). Vale enquanto o painel estiver aberto.
static SESSAO: Mutex<Option<Value>> = Mutex::new(None);

fn sessao() -> Option<Value> {
    SESSAO.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn definir_sessao(usuario: Option<Value>) {
    *SESSAO.lock().unwrap_or_else(PoisonError::into_inner) = usuario;
}

fn quem_entrou() -> String {
    sessao().and_then(|u| u["login"].as_str().map(str::to_owned)).unwrap_or_default()
}

/// Um login ou uma confirmação recusados esperam um pouco antes da resposta.
fn atrasar_recusa<T>(resultado: &Result<T, Box<dyn Error>>) {
    if resultado.is_err() {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// O database do servidor está configurado e abre: então há usuários para confirmar.
fn exige_confirmacao() -> bool {
    Config::ler().is_ok_and(|c| c.raiz.is_some())
        && repassar(json!({"acao": "database_disponivel"}))
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
}

/// Confere a confirmação de nível 4 no serviço e devolve quem confirmou.
fn confirmado(autorizacao: &str) -> Result<String, Box<dyn Error>> {
    if sessao().is_none() {
        return Err(tipado("Login", "Entre no painel do servidor para continuar."));
    }
    let resposta = repassar(json!({"acao": "conferir_autorizacao", "autorizacao": autorizacao}))?;
    Ok(resposta["login"].as_str().unwrap_or_default().to_owned())
}

/// Ações que servem para recuperar o servidor: conferem a confirmação só quando há database.
fn confirmado_se_houver_database(autorizacao: &str) -> Result<String, Box<dyn Error>> {
    if exige_confirmacao() { confirmado(autorizacao) } else { Ok(String::new()) }
}

fn registrar(quem: &str, evento: &str) {
    if quem.is_empty() {
        nucleo::registro::info("servidor", &format!("painel={evento}"));
    } else {
        nucleo::registro::info("servidor", &format!("painel={evento} usuario={quem}"));
    }
}

type Saida = Arc<Mutex<io::Stdout>>;

fn enviar(saida: &Saida, dados: &Value) {
    let saida = saida.lock().unwrap_or_else(PoisonError::into_inner);
    let mut saida = saida.lock();
    let _ = writeln!(saida, "{dados}");
    let _ = saida.flush();
}

pub(super) fn executar() -> Result<(), Box<dyn Error>> {
    if io::stdin().is_terminal() {
        return Err(io::Error::other("Abra o Baiacu NFS-e Server pelo atalho do menu Iniciar.").into());
    }
    let saida: Saida = Arc::new(Mutex::new(io::stdout()));
    if !windows::administrador() {
        enviar(&saida, &json!({"tipo": "sem_permissao", "mensagem": "Abra o painel pelo atalho do Baiacu NFS-e Server e permita o acesso de administrador."}));
    }
    nucleo::registro::info("servidor", "painel=aberto");
    // O nível do log do painel acompanha o do serviço desde a abertura (se ele responder).
    if let Ok(situacao) = repassar(json!({"acao": "logs"})) {
        seguir_nivel_do_servico(&situacao);
    }
    // Operações que mexem no serviço ou no database acontecem uma de cada vez.
    let exclusiva = Arc::new(Mutex::new(()));
    for linha in io::stdin().lock().lines() {
        let Ok(linha) = linha else { break };
        let pedido: Pedido = match serde_json::from_str(&linha) {
            Ok(pedido) => pedido,
            Err(_) => {
                let id = serde_json::from_str::<Value>(&linha).ok().and_then(|v| v["id"].as_u64());
                enviar(&saida, &json!({"id": id, "erro": "Pedido desconhecido."}));
                continue;
            }
        };
        let saida = Arc::clone(&saida);
        let exclusiva = Arc::clone(&exclusiva);
        std::thread::spawn(move || {
            let id = pedido.id;
            let progresso = |dados: &Value| enviar(&saida, &json!({"id": id, "progresso": dados}));
            let resultado = atender(pedido.acao, &exclusiva, &progresso);
            enviar(
                &saida,
                &match resultado {
                    Ok(valor) => json!({"id": id, "ok": valor}),
                    Err(erro) => match erro.downcast_ref::<ErroTipado>() {
                        Some(tipado) => json!({"id": id, "erro": tipado.mensagem, "tipo": tipado.tipo}),
                        None => json!({"id": id, "erro": erro.to_string()}),
                    },
                },
            );
        });
    }
    nucleo::registro::info("servidor", "painel=fechado");
    nucleo::registro::sincronizar();
    Ok(())
}

type Resultado = Result<Value, Box<dyn Error>>;

fn atender(acao: Acao, exclusiva: &Mutex<()>, progresso: &dyn Fn(&Value)) -> Resultado {
    if !windows::administrador() {
        return Err(io::Error::other(
            "Abra o painel pelo atalho do Baiacu NFS-e Server e permita o acesso de administrador.",
        )
        .into());
    }
    let exclusiva = || {
        exclusiva.try_lock().map_err(|_| {
            io::Error::other("Aguarde a operação em andamento terminar.")
        })
    };
    // Com database configurado, só o estado, o login e o caminho de recuperação funcionam
    // antes de alguém entrar.
    let livre = matches!(
        acao,
        Acao::Estado { .. }
            | Acao::RegistrarTela { .. }
            | Acao::Entrar { .. }
            | Acao::RedefinirMaster { .. }
            | Acao::Iniciar
            | Acao::InstalarServico
            | Acao::SelecionarDatabase { .. }
            | Acao::CriarDatabase { .. }
            | Acao::VerificarAtualizacao
            | Acao::Atualizar { .. }
    );
    if !livre && sessao().is_none() && Config::ler().is_ok_and(|c| c.raiz.is_some()) {
        return Err(tipado("Login", "Entre no painel do servidor para continuar."));
    }
    match acao {
        Acao::Estado { desde } => estado(desde),
        Acao::RegistrarTela { linhas } => {
            registrar_tela(&linhas);
            Ok(Value::Null)
        }
        Acao::Entrar { login, senha } => {
            let resultado = repassar(json!({"acao": "entrar", "login": login, "senha": senha}));
            atrasar_recusa(&resultado);
            let usuario = resultado?;
            definir_sessao(Some(usuario.clone()));
            Ok(usuario)
        }
        Acao::Sair => {
            registrar(&quem_entrou(), "saiu");
            definir_sessao(None);
            Ok(Value::Null)
        }
        Acao::Autorizar { login, senha } => {
            let resultado = repassar(json!({"acao": "autorizar", "login": login, "senha": senha}));
            atrasar_recusa(&resultado);
            resultado
        }
        Acao::RedefinirMaster { senha_mestra, nova_senha, novo_login, novo_nome } => {
            let resultado = repassar(json!({
                "acao": "redefinir_master", "senha_mestra": senha_mestra, "nova_senha": nova_senha,
                "novo_login": novo_login, "novo_nome": novo_nome,
            }));
            atrasar_recusa(&resultado);
            resultado
        }
        Acao::Codigo => repassar(json!({"acao": "codigo"})),
        Acao::GerarCodigo { autorizacao } => {
            repassar(json!({"acao": "gerar_codigo", "autorizacao": autorizacao}))
        }
        Acao::Aprovacao { ativa, autorizacao } => {
            repassar(json!({"acao": "aprovacao", "ativa": ativa, "autorizacao": autorizacao}))
        }
        Acao::Liberar { computador, autorizacao } => {
            repassar(json!({"acao": "liberar", "id": computador, "autorizacao": autorizacao}))
        }
        Acao::Bloquear { computador, autorizacao } => {
            repassar(json!({"acao": "bloquear", "id": computador, "autorizacao": autorizacao}))
        }
        Acao::Excluir { computador, autorizacao } => {
            repassar(json!({"acao": "excluir", "id": computador, "autorizacao": autorizacao}))
        }
        Acao::Iniciar => {
            let _vez = exclusiva()?;
            windows::iniciar(&servico()?)?;
            Ok(Value::Null)
        }
        // Recria o serviço que sumiu do Windows (o login depende dele). Com o serviço presente,
        // quem o atualiza é o instalador.
        Acao::InstalarServico => {
            let _vez = exclusiva()?;
            if let Servico::Presente(_) = windows::abrir_servico(ServiceAccess::QUERY_STATUS)? {
                return Err(io::Error::other("O serviço do Baiacu NFS-e Server já está instalado.").into());
            }
            super::instalacao::instalar()?;
            nucleo::registro::info("servidor", "painel=servico_instalado");
            Ok(Value::Null)
        }
        Acao::Parar { autorizacao } => {
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            windows::parar(&servico()?)?;
            registrar(&quem, "servico_parado");
            Ok(Value::Null)
        }
        Acao::Reiniciar { autorizacao } => {
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            let servico = servico()?;
            windows::parar(&servico)?;
            windows::iniciar(&servico)?;
            registrar(&quem, "servico_reiniciado");
            Ok(Value::Null)
        }
        Acao::Porta { porta, autorizacao } => {
            if porta == 0 {
                return Err(io::Error::other("Informe uma porta entre 1 e 65535.").into());
            }
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            let servico = servico()?;
            let mut configuracao = Config::ler()?;
            if configuracao.porta_web_aberta() && configuracao.painel_web().porta == porta {
                return Err(io::Error::other("Esta porta é a porta HTTPS da aba WEB. Escolha outra.").into());
            }
            windows::parar(&servico)?;
            configuracao.porta = porta;
            configuracao.gravar()?;
            registrar(&quem, &format!("porta_alterada porta={porta}"));
            windows::iniciar(&servico)?;
            Ok(Value::Null)
        }
        Acao::PainelWeb { ativo, endereco, porta, caminho, autorizacao } => {
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            let mut configuracao = Config::ler()?;
            // A porta WEB roda no serviço: ele reinicia para valer. O Firewall do Windows já libera
            // o servidor (a regra do instalador é do programa, não da porta).
            configuracao.definir_painel_web(ativo, &endereco, porta, caminho.as_deref())?;
            registrar(&quem, &format!(
                "painel_servidor_alterado ativo={} endereco={} porta={porta} caminho={}",
                if ativo { "sim" } else { "nao" },
                endereco.trim(),
                configuracao.painel_web().caminho,
            ));
            let aviso = reiniciar_servico();
            com_aviso(json!({"painel_web": configuracao.painel_web()}), aviso)
        }
        Acao::ClienteWeb { ativo, limite, caminho, autorizacao } => {
            let quem = confirmado(&autorizacao)?;
            let _vez = exclusiva()?;
            let mut configuracao = Config::ler()?;
            configuracao.definir_cliente_web(ativo, limite, &caminho)?;
            registrar(&quem, &format!(
                "cliente_web_alterado ativo={} limite={limite} caminho={}",
                if ativo { "sim" } else { "nao" },
                configuracao.cliente_web().caminho,
            ));
            let aviso = reiniciar_servico();
            com_aviso(json!({"cliente_web": configuracao.cliente_web(), "painel_web": configuracao.painel_web()}), aviso)
        }
        Acao::SelecionarDatabase { pasta, autorizacao } => {
            let quem = confirmado_se_houver_database(&autorizacao)?;
            let _vez = exclusiva()?;
            let valor = selecionar_database(&pasta)?;
            registrar(&quem, "database_selecionado");
            // Outro database, outros usuários: quem estava no painel entra de novo.
            definir_sessao(None);
            Ok(valor)
        }
        Acao::CriarDatabase { nome, login, senha, confirma, codigo, pasta, autorizacao } => {
            let quem = confirmado_se_houver_database(&autorizacao)?;
            let _vez = exclusiva()?;
            let valor = criar_database(&nome, &login, &senha, &confirma, &codigo, pasta.as_deref())?;
            registrar(&quem, "database_criado");
            // Quem acabou de criar a conta MASTER já está no painel.
            definir_sessao(Some(json!({
                "login": login.trim().to_uppercase(),
                "nome": nome.trim().to_uppercase(),
                "nivel": 4,
            })));
            Ok(valor)
        }
        Acao::DefinirRegras { regras, autorizacao } => repassar(json!({
            "acao": "definir_regras", "regras": regras, "autorizacao": autorizacao,
        })),
        Acao::Logs => {
            let situacao = repassar(json!({"acao": "logs"}))?;
            seguir_nivel_do_servico(&situacao);
            Ok(situacao)
        }
        Acao::ConfigurarLogs { max_mb, dias, mascarar, nivel, autorizacao } => {
            let situacao = repassar(json!({
                "acao": "configurar_logs", "max_mb": max_mb, "dias": dias, "mascarar": mascarar,
                "nivel": nivel, "autorizacao": autorizacao,
            }))?;
            // Os logs do painel seguem a mesma regra dos logs do serviço (o nível também: a
            // trilha do painel só grava no nível com trilha).
            let nivel = nivel.as_deref().and_then(nucleo::registro::NivelLog::de);
            let _ = nucleo::registro::configurar(max_mb, dias, mascarar, nivel);
            Ok(situacao)
        }
        Acao::ConferirNotas { login, senha } => {
            let _vez = exclusiva()?;
            let _longa = Longa::comecar();
            repassar(json!({"acao": "conferir_notas", "login": login, "senha": senha}))
        }
        Acao::FazerBackup { login, senha, partes, destino } => {
            let _vez = exclusiva()?;
            let _longa = Longa::comecar();
            fazer_backup(&login, &senha, &partes, &destino)
        }
        Acao::RestaurarBackup { login, senha, arquivo, senha_mestra, partes } => {
            let _vez = exclusiva()?;
            let _longa = Longa::comecar();
            let valor = restaurar_backup(&login, &senha, Path::new(&arquivo), &senha_mestra, &partes)?;
            // Os usuários agora são os do backup: quem estava no painel entra de novo.
            definir_sessao(None);
            Ok(valor)
        }
        Acao::TrocarSenhaMestra { login, senha } => {
            let _vez = exclusiva()?;
            let _longa = Longa::comecar();
            let valor = repassar(json!({"acao": "trocar_senha_mestra", "login": login, "senha": senha}))?;
            nucleo::registro::info("servidor", "painel=senha_mestra_trocada");
            com_aviso(valor, reiniciar_servico())
        }
        Acao::VerificarAtualizacao => super::atualizacao::verificar(),
        Acao::Atualizar { versao, autorizacao } => {
            let quem = confirmado_se_houver_database(&autorizacao)?;
            let _vez = exclusiva()?;
            registrar(&quem, &format!("atualizacao_pedida versao={versao}"));
            super::atualizacao::atualizar(&versao, progresso)
        }
    }
}

fn servico() -> io::Result<windows_service::service::Service> {
    match windows::abrir_servico(ServiceAccess::QUERY_STATUS | ServiceAccess::START | ServiceAccess::STOP)? {
        Servico::Presente(servico) => Ok(servico),
        Servico::Ausente => Err(io::Error::other(
            "O serviço do Baiacu NFS-e Server não está instalado. Use Instalar serviço, no painel.",
        )),
    }
}

/// O processo do serviço em execução, para conferir o canal administrativo.
fn pid_em_execucao() -> io::Result<u32> {
    let servico = match windows::abrir_servico(ServiceAccess::QUERY_STATUS)? {
        Servico::Presente(servico) => servico,
        Servico::Ausente => {
            return Err(io::Error::other("O serviço do Baiacu NFS-e Server não está instalado."));
        }
    };
    let status = servico.query_status().map_err(io::Error::other)?;
    match (status.current_state, status.process_id) {
        (ServiceState::Running, Some(pid)) => Ok(pid),
        _ => Err(io::Error::other("Inicie o serviço do servidor para continuar.")),
    }
}

fn repassar(pedido: Value) -> Resultado {
    let resposta = canal::consultar(pid_em_execucao()?, &pedido)?;
    match resposta.get("ok") {
        Some(valor) => Ok(valor.clone()),
        None => {
            let mensagem = resposta["erro"]
                .as_str()
                .unwrap_or("O serviço não concluiu o pedido.")
                .to_owned();
            Err(match resposta["tipo"].as_str() {
                Some(tipo) => tipado(tipo, mensagem),
                None => io::Error::other(mensagem).into(),
            })
        }
    }
}

/// Restaurar um backup e trocar a senha mestra acontecem dentro do serviço, que é o dono dos
/// bancos (nenhum outro processo regrava os arquivos nem mexe nas permissões deles). Depois, o
/// serviço reinicia: as sessões abertas usavam a chave antiga e os computadores entram de novo.
fn reiniciar_servico() -> Option<String> {
    let servico = match servico() {
        Ok(servico) => servico,
        Err(erro) => return Some(erro.to_string()),
    };
    windows::parar(&servico)
        .and_then(|()| windows::iniciar(&servico))
        .err()
        .map(|erro| erro.to_string())
}

fn com_aviso(mut valor: Value, aviso: Option<String>) -> Resultado {
    if let Some(aviso) = aviso {
        valor["aviso"] = json!(aviso);
    }
    Ok(valor)
}

/// O arquivo escolhido pode estar numa pasta que a conta do serviço não lê: ele vai antes para
/// a pasta de dados do servidor e é apagado de lá no fim.
fn restaurar_backup(login: &str, senha: &str, arquivo: &Path, senha_mestra: &str, partes: &[String]) -> Resultado {
    let pasta = config::dados()?.join("backup");
    std::fs::create_dir_all(&pasta)?;
    let copia = pasta.join(format!(
        "restaurar-{}.zip",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
    ));
    std::fs::copy(arquivo, &copia).map_err(|erro| {
        io::Error::other(format!("Não foi possível ler o backup {}: {erro}", arquivo.display()))
    })?;
    let resultado = repassar(json!({
        "acao": "restaurar_backup", "login": login, "senha": senha,
        "arquivo": copia, "senha_mestra": senha_mestra, "partes": partes,
    }));
    let _ = std::fs::remove_file(&copia);
    let valor = resultado?;
    nucleo::registro::info("servidor", "painel=backup_restaurado");
    com_aviso(valor, reiniciar_servico())
}

/// O serviço grava o backup na pasta de dados dele; aqui ele vai para onde o administrador
/// escolheu e a cópia da pasta de dados é apagada.
fn fazer_backup(login: &str, senha: &str, partes: &[String], destino: &Path) -> Resultado {
    let feito = repassar(json!({
        "acao": "fazer_backup", "login": login, "senha": senha, "partes": partes,
    }))?;
    let origem = PathBuf::from(feito["arquivo"].as_str().unwrap_or_default());
    if !origem.is_file() {
        return Err(io::Error::other("O serviço não gerou o arquivo do backup.").into());
    }
    let copia = std::fs::copy(&origem, destino);
    let _ = std::fs::remove_file(&origem);
    copia.map_err(|erro| {
        io::Error::other(format!("Não foi possível gravar o backup em {}: {erro}", destino.display()))
    })?;
    let mut valor = feito;
    valor["arquivo"] = json!(destino);
    Ok(valor)
}

fn estado(desde: u64) -> Resultado {
    let configuracao = Config::ler()?;
    let logado = sessao();
    let mut resposta = json!({
        "versao": nucleo::atualizacao::VERSAO,
        "logado": logado,
        "configurado": configuracao.raiz.is_some(),
        "database": configuracao.raiz.as_ref().map(|raiz| raiz.join("database")),
        // Onde "Criar novo database" cria quando ninguém escolhe a pasta, e se ela está livre.
        "pasta_padrao": config::dados()?,
        "pasta_padrao_livre": !config::existe_database(&config::dados()?),
        "porta": configuracao.porta,
        "painel_web": configuracao.painel_web(),
        "cliente_web": configuracao.cliente_web(),
        "baiacu_web_instalado": config::pasta_baiacu_web().is_some_and(|p| p.join("index.html").is_file()),
        "logs": config::logs()?,
        "logs_painel": config::logs_painel()?,
        // O painel só monta a trilha da tela quando o nível do log pede.
        "nivel_log": nucleo::registro::nivel().chave(),
    });
    let servico = windows::abrir_servico(ServiceAccess::QUERY_STATUS)?;
    let Servico::Presente(servico) = servico else {
        resposta["servico"] = json!("ausente");
        return Ok(resposta);
    };
    let status = servico.query_status().map_err(io::Error::other)?;
    resposta["servico"] = json!(windows::fase(status.current_state));
    if let (ServiceState::Running, Some(pid)) = (status.current_state, status.process_id) {
        match canal::consultar(pid, &json!({"acao": "listar", "desde": desde})) {
            Ok(servidor) => match servidor.get("ok").and_then(Value::as_object) {
                Some(dados) => {
                    // Antes do login, só a situação do serviço (sem computadores e operações).
                    let restrito = logado.is_none() && configuracao.raiz.is_some();
                    for (chave, valor) in dados {
                        if restrito && !matches!(chave.as_str(), "situacao" | "porta" | "database_ok") {
                            continue;
                        }
                        resposta[chave] = valor.clone();
                    }
                }
                None => resposta["aviso"] = servidor["erro"].clone(),
            },
            // Durante uma operação demorada o canal fica ocupado com ela.
            Err(_) if OPERACAO_LONGA.load(std::sync::atomic::Ordering::Relaxed) => {}
            Err(erro) => resposta["aviso"] = json!(erro.to_string()),
        }
    }
    Ok(resposta)
}

fn selecionar_database(pasta: &Path) -> Resultado {
    let raiz = database::raiz_de_database_existente(pasta)?;
    let servico = servico()?;
    windows::parar(&servico)?;
    if !raiz.starts_with(config::dados()?) {
        windows::liberar_database_para_servico(&raiz.join("database"))?;
    }
    let mut configuracao = Config::ler()?;
    configuracao.raiz = Some(raiz.clone());
    configuracao.gravar()?;
    windows::iniciar(&servico)?;
    Ok(json!({"database": raiz.join("database")}))
}

/// Cria um database vazio com a conta MASTER (e o código de autorização dela) e devolve a
/// senha mestra (mostrada uma vez). O database fica em `pasta` (ou na pasta de dados do
/// servidor); o database que estava em uso continua onde estava e pode ser escolhido de novo
/// em Selecionar outro database.
fn criar_database(
    nome: &str,
    login: &str,
    senha: &str,
    confirma: &str,
    codigo: &str,
    pasta: Option<&Path>,
) -> Resultado {
    // Conferido antes de criar qualquer coisa.
    let codigo = database::conferir_master(nome, login, senha, confirma, codigo)?;
    let raiz = match pasta {
        Some(pasta) => database::raiz_para_database_novo(pasta)?,
        None => config::dados()?,
    };
    if config::existe_database(&raiz) {
        return Err(io::Error::other(format!(
            "Já existe um database em {}. Escolha outra pasta para o database novo.",
            raiz.join("database").display()
        ))
        .into());
    }
    let servico = servico()?;
    windows::parar(&servico)?;
    let criado = (|| -> Result<String, Box<dyn Error>> {
        // Fora da pasta de dados do servidor, a conta do serviço recebe acesso só à pasta
        // database (nunca à pasta de cima, que o usuário escolheu e pode ter outras coisas).
        if !raiz.starts_with(config::dados()?) {
            let database = raiz.join("database");
            std::fs::create_dir_all(&database).map_err(|_| {
                io::Error::other(format!("Não foi possível criar a pasta {}.", database.display()))
            })?;
            windows::liberar_database_para_servico(&database)?;
        }
        let senha_mestra = database::criar_banco(&raiz, nome, login, senha, &codigo)?;
        let gravado = Config::ler().and_then(|mut configuracao| {
            configuracao.raiz = Some(raiz.clone());
            configuracao.gravar()
        });
        if let Err(erro) = gravado {
            // Sem a configuração, o serviço não usaria o database novo, e a senha mestra dele
            // não chegaria a ninguém: ele é desfeito.
            database::desfazer(&raiz);
            return Err(erro.into());
        }
        Ok(senha_mestra)
    })();
    let senha_mestra = match criado {
        Ok(senha_mestra) => senha_mestra,
        Err(erro) => {
            // Nada mudou na configuração: o serviço volta com o database que já usava.
            let _ = windows::iniciar(&servico);
            return Err(erro);
        }
    };
    // A senha mestra volta mesmo se o serviço demorar a subir: ela não pode se perder.
    let aviso = windows::iniciar(&servico).err().map(|erro| erro.to_string());
    Ok(json!({"senha_mestra": senha_mestra, "database": raiz.join("database"), "aviso": aviso}))
}

