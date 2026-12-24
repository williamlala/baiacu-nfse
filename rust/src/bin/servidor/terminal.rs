//! Menu interativo e conexão administrativa local do servidor Linux.
use std::{
    env,
    fs::{self, File, Permissions},
    io::{self, BufRead, BufReader, IsTerminal, Read, Seek, SeekFrom, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::UnixStream,
    },
    path::Path,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use rustix::termios::{
    LocalModes, OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcgetwinsize, tcsetattr,
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream as Conexao},
    sync::Semaphore,
    time::timeout,
};
use zeroize::Zeroizing;

use super::{
    config,
    motor::Motor,
    web::{self, Sessao},
};

const SOCKET: &str = "painel-terminal.sock";
const OCIOSIDADE: Duration = Duration::from_secs(15 * 60);

pub(super) fn iniciar_escuta(dados: &Path, motor: Arc<Motor>) -> io::Result<()> {
    let caminho = dados.join(SOCKET);
    match fs::symlink_metadata(&caminho) {
        Ok(m) if m.file_type().is_socket() => fs::remove_file(&caminho)?,
        Ok(_) => {
            return Err(io::Error::other(
                "O caminho do painel de terminal está ocupado.",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    // O volume é privado e cada sessão ainda precisa autenticar uma conta de nível 4.
    let listener = UnixListener::bind(&caminho)?;
    fs::set_permissions(&caminho, Permissions::from_mode(0o600))?;
    tokio::spawn(async move {
        let vagas = Arc::new(Semaphore::new(8));
        loop {
            let fluxo = match listener.accept().await {
                Ok((fluxo, _)) => fluxo,
                Err(e) => {
                    nucleo::registro::erro(
                        "servidor",
                        &format!("painel_terminal=escuta_encerrada {e}"),
                    );
                    break;
                }
            };
            let Ok(vaga) = Arc::clone(&vagas).try_acquire_owned() else {
                continue;
            };
            let motor = Arc::clone(&motor);
            tokio::spawn(async move {
                let _vaga = vaga;
                let _ = atender(fluxo, motor).await;
            });
        }
    });
    Ok(())
}

async fn atender(fluxo: Conexao, motor: Arc<Motor>) -> io::Result<()> {
    let sessao = Arc::new(Mutex::new(Sessao::terminal()));
    let (leitura, mut escrita) = fluxo.into_split();
    let mut leitura = tokio::io::BufReader::new(leitura);
    let mut linha = Zeroizing::new(Vec::new());
    loop {
        linha.clear();
        let mut limite = (&mut leitura).take((web::LIMITE_MENSAGEM + 1) as u64);
        let n = timeout(OCIOSIDADE, limite.read_until(b'\n', &mut linha)).await??;
        if n == 0 {
            return Ok(());
        }
        if n > web::LIMITE_MENSAGEM || linha.last() != Some(&b'\n') {
            return Err(io::Error::other("Pedido do terminal excedeu o limite."));
        }
        let pedido = serde_json::from_slice(&linha)?;
        let (motor, sessao) = (Arc::clone(&motor), Arc::clone(&sessao));
        let resposta =
            tokio::task::spawn_blocking(move || web::processar_pedido(pedido, &sessao, &motor))
                .await
                .map_err(io::Error::other)?;
        let mut texto = Zeroizing::new(resposta.to_string());
        texto.push('\n');
        timeout(Duration::from_secs(10), escrita.write_all(texto.as_bytes())).await??;
    }
}

/// Recusa do servidor, com o tipo que ele deu (por exemplo "SenhaMestraNecessaria"). Na tela
/// aparece só a mensagem.
#[derive(Debug)]
struct Recusa {
    tipo: String,
    mensagem: String,
}

impl std::fmt::Display for Recusa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.mensagem)
    }
}

impl std::error::Error for Recusa {}

/// O tipo da recusa do servidor ("" quando o erro não veio dele).
fn tipo_da_recusa(e: &io::Error) -> &str {
    e.get_ref()
        .and_then(|interno| interno.downcast_ref::<Recusa>())
        .map_or("", |recusa| recusa.tipo.as_str())
}

struct Painel {
    fluxo: BufReader<UnixStream>,
    login: String,
    proximo: u64,
}

impl Painel {
    fn chamar(&mut self, acao: &str, mut dados: Value) -> io::Result<Value> {
        let id = self.proximo;
        self.proximo += 1;
        dados["id"] = json!(id);
        dados["acao"] = json!(acao);
        let texto = Zeroizing::new(dados.to_string());
        let escrita = self.fluxo.get_mut();
        escrita.write_all(texto.as_bytes())?;
        escrita.write_all(b"\n")?;
        let mut resposta = Zeroizing::new(String::new());
        if self.fluxo.read_line(&mut resposta)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "A conexão com o servidor foi encerrada.",
            ));
        }
        let mut resposta: Value = serde_json::from_str(&resposta)?;
        if resposta["id"] != id {
            return Err(io::Error::other("Resposta inválida do servidor."));
        }
        if let Some(erro) = resposta["erro"].as_str() {
            return Err(io::Error::other(Recusa {
                tipo: resposta["tipo"].as_str().unwrap_or_default().to_owned(),
                mensagem: limpo(erro),
            }));
        }
        Ok(resposta["ok"].take())
    }

    fn com_senha(&mut self, acao: &str, mut dados: Value) -> io::Result<Value> {
        let senha = segredo("Senha de nível 4")?;
        dados["login"] = json!(self.login);
        dados["senha"] = json!(senha.as_str());
        self.chamar(acao, dados)
    }

    fn autorizar(&mut self) -> io::Result<Value> {
        Ok(self.com_senha("autorizar", json!({}))?["autorizacao"].take())
    }

    fn confirmar(&mut self, acao: &str, mut dados: Value) -> io::Result<Value> {
        dados["autorizacao"] = self.autorizar()?;
        self.chamar(acao, dados)
    }

    fn estado(&mut self) -> io::Result<Value> {
        self.chamar("estado", json!({}))
    }
}

pub(super) fn executar() -> Result<(), Box<dyn std::error::Error>> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(io::Error::other(
            "Abra o painel em um terminal interativo: docker compose exec baiacu baiacu-painel",
        )
        .into());
    }
    let fluxo = UnixStream::connect(config::dados()?.join(SOCKET)).map_err(|e| {
        io::Error::other(format!(
            "Servidor indisponível. Confira docker compose ps e docker compose logs baiacu. ({e})"
        ))
    })?;
    let mut painel = Painel {
        fluxo: BufReader::new(fluxo),
        login: String::new(),
        proximo: 1,
    };
    let resultado = sessao(&mut painel);
    println!();
    match resultado {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(()),
        Err(e) => Err(e.into()),
    }
}

// ------------------------------------------------------------------------------------------- //
// Aparência: cores, largura, caixas e mensagens
// ------------------------------------------------------------------------------------------- //

/// Cores só num terminal que as aceita: `NO_COLOR` (qualquer valor) ou `TERM=dumb` desligam.
fn cores() -> bool {
    static CORES: OnceLock<bool> = OnceLock::new();
    *CORES.get_or_init(|| {
        env::var_os("NO_COLOR").is_none()
            && env::var("TERM").map_or(true, |t| t != "dumb")
            && io::stdout().is_terminal()
    })
}

/// Largura das caixas e das linhas, pelo tamanho da janela do terminal.
fn largura() -> usize {
    tcgetwinsize(io::stdout())
        .map(|t| usize::from(t.ws_col))
        .unwrap_or(80)
        .saturating_sub(2)
        .clamp(44, 92)
}

fn pintar(codigo: &str, texto: &str) -> String {
    if cores() {
        format!("\x1b[{codigo}m{texto}\x1b[0m")
    } else {
        texto.to_owned()
    }
}

fn negrito(texto: &str) -> String {
    pintar("1", texto)
}

fn fraco(texto: &str) -> String {
    pintar("2", texto)
}

fn destaque(texto: &str) -> String {
    pintar("1;36", texto)
}

fn verde(texto: &str) -> String {
    pintar("32", texto)
}

fn amarelo(texto: &str) -> String {
    pintar("33", texto)
}

fn vermelho(texto: &str) -> String {
    pintar("31", texto)
}

/// Colunas que o texto ocupa na tela, sem as sequências de cor.
fn visivel(texto: &str) -> usize {
    let mut colunas = 0;
    let mut sequencia = false;
    for c in texto.chars() {
        if sequencia {
            sequencia = c != 'm';
        } else if c == '\x1b' {
            sequencia = true;
        } else {
            colunas += 1;
        }
    }
    colunas
}

/// O texto (sem cor) em linhas de até `maximo` colunas, quebrando entre as palavras.
fn quebrar(texto: &str, maximo: usize) -> Vec<String> {
    let mut linhas = vec![String::new()];
    for palavra in texto.split_whitespace() {
        let atual = linhas.last_mut().expect("sempre há uma linha");
        if !atual.is_empty() && atual.chars().count() + 1 + palavra.chars().count() > maximo {
            linhas.push(caber(palavra, maximo));
        } else {
            if !atual.is_empty() {
                atual.push(' ');
            }
            atual.push_str(&caber(palavra, maximo));
        }
    }
    linhas
}

/// O texto (sem cor) cortado para caber em `maximo` colunas.
fn caber(texto: &str, maximo: usize) -> String {
    if texto.chars().count() <= maximo {
        return texto.to_owned();
    }
    let mut curto: String = texto.chars().take(maximo.saturating_sub(1)).collect();
    curto.push('…');
    curto
}

fn limpar_tela() {
    if env::var("TERM").map_or(true, |t| t != "dumb") {
        print!("\x1b[H\x1b[2J");
    }
}

fn caixa(linhas: &[String]) {
    let l = largura();
    println!("{}", fraco(&format!("╭{}╮", "─".repeat(l - 2))));
    for linha in linhas {
        let sobra = (l - 4).saturating_sub(visivel(linha));
        println!("{} {linha}{} {}", fraco("│"), " ".repeat(sobra), fraco("│"));
    }
    println!("{}", fraco(&format!("╰{}╯", "─".repeat(l - 2))));
}

/// Título de uma tela ou de um grupo de informações.
fn titulo(texto: &str) {
    println!();
    println!("  {}", destaque(texto));
}

fn grupo(texto: &str) {
    println!();
    println!("  {}", negrito(&texto.to_uppercase()));
}

/// Uma informação: o nome em cinza, alinhado, e o valor.
fn item(nome: &str, valor: impl AsRef<str>) {
    println!("    {}  {}", fraco(&format!("{nome:<28}")), valor.as_ref());
}

/// Uma frase com o símbolo na frente, quebrada entre as palavras na largura do terminal (as
/// linhas seguintes alinham com o texto, não com o símbolo).
fn frase(simbolo: &str, texto: &str) {
    let linhas = quebrar(&limpo(texto), largura().saturating_sub(4));
    for (i, linha) in linhas.iter().enumerate() {
        if i == 0 {
            println!("  {simbolo} {linha}");
        } else {
            println!("    {linha}");
        }
    }
}

fn sucesso(texto: &str) {
    println!();
    frase(&verde("✔"), texto);
}

fn falha(texto: &str) {
    println!();
    frase(&vermelho("✖"), texto);
}

fn nota(texto: &str) {
    frase(&amarelo("!"), texto);
}

/// Texto explicativo (sem símbolo), quebrado entre as palavras.
fn explicar(texto: &str) {
    for linha in quebrar(texto, largura().saturating_sub(2)) {
        println!("  {linha}");
    }
}

fn pausar() -> io::Result<()> {
    println!();
    print!("  {} ", fraco("Enter para voltar ao menu"));
    io::stdout().flush()?;
    let mut linha = String::new();
    if io::stdin().read_line(&mut linha)? == 0 {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "Entrada encerrada."));
    }
    Ok(())
}

/// O símbolo colorido e o texto da situação do servidor.
fn fase(situacao: &Value) -> (String, String) {
    let mensagem = campo(situacao, "mensagem");
    let (simbolo, padrao) = match situacao["fase"].as_str().unwrap_or_default() {
        "em_execucao" => (verde("●"), "Em execução."),
        "pausado" => (amarelo("●"), "Servidor pausado: os computadores não conseguem conectar."),
        "iniciando" => (amarelo("○"), "Iniciando."),
        "aguardando_configuracao" => (amarelo("○"), "Aguardando a configuração do database."),
        "falha" => (vermelho("●"), "Falha ao iniciar."),
        _ => (fraco("○"), "Situação desconhecida."),
    };
    let texto = if mensagem == "—" { padrao.to_owned() } else { mensagem };
    (simbolo, texto)
}

/// A versão do servidor (antes do login, a do próprio executável, que é o mesmo do servidor).
fn versao(estado: &Value) -> String {
    limpo(estado["versao"].as_str().unwrap_or(nucleo::atualizacao::VERSAO))
}

fn conectado(pc: &Value) -> bool {
    pc["situacao"] == "liberado" && pc["conexoes"].as_u64().unwrap_or(0) > 0
}

/// A caixa do topo de cada tela: versão, situação, portas, computadores e quem está conectado.
fn cabecalho(estado: &Value, login: &str) {
    limpar_tela();
    let l = largura() - 4;
    let (simbolo, situacao) = fase(&estado["situacao"]);
    let mut linhas = vec![
        format!(
            "{}  {}",
            negrito("Baiacu NFS-e Server"),
            fraco(&format!("versão {}", versao(estado)))
        ),
        format!("{simbolo} {}", caber(&situacao, l - 2)),
    ];
    if let (Some(porta), Some(web)) = (estado["porta"].as_u64(), estado["painel_web"].as_object()) {
        let porta_web = web.get("porta").and_then(Value::as_u64).unwrap_or(8444);
        let painel = web.get("ativo") == Some(&Value::Bool(true));
        let web = match (painel, estado["cliente_web"]["ativo"] == true) {
            (false, false) => "WEB desativada".to_owned(),
            (true, false) => format!("WEB na porta {porta_web}: Painel Servidor"),
            (false, true) => format!("WEB na porta {porta_web}: Baiacu Cliente WEB"),
            (true, true) => format!("WEB na porta {porta_web}: Painel Servidor e Baiacu Cliente WEB"),
        };
        linhas.push(fraco(&caber(&format!("Clientes na porta {porta} · {web}"), l)));
    }
    if let Some(pcs) = estado["computadores"].as_array() {
        let conectados = pcs.iter().filter(|pc| conectado(pc)).count();
        let pendentes = pcs.iter().filter(|pc| pc["situacao"] == "pendente").count();
        let mut texto = format!("Computadores: {conectados} conectado(s) de {} cadastrado(s)", pcs.len());
        if pendentes > 0 {
            texto.push_str(&format!(" · {pendentes} aguardando aprovação"));
        }
        linhas.push(fraco(&caber(&texto, l)));
    }
    if estado["atualizacao"]["disponivel"] == true {
        let nova = limpo(estado["atualizacao"]["versao"].as_str().unwrap_or_default());
        linhas.push(amarelo(&caber(&format!("Versão {nova} disponível: veja Versão e atualização"), l)));
    }
    if estado["relogio"]["situacao"] == "errado" {
        let resumo = limpo(estado["relogio"]["resumo"].as_str().unwrap_or_default());
        linhas.push(amarelo(&caber(&format!("Relógio errado ({resumo}): veja Resumo das configurações"), l)));
    }
    if !login.is_empty() {
        linhas.push(fraco(&caber(&format!("Conectado como {login}"), l)));
    }
    caixa(&linhas);
}

// ------------------------------------------------------------------------------------------- //
// Menus e entrada
// ------------------------------------------------------------------------------------------- //

fn opcao(numero: usize) -> String {
    pintar("1;33", &format!("{numero:>2}"))
}

fn escolher(maximo: usize) -> io::Result<usize> {
    loop {
        println!();
        if let Ok(qual) = ler("Opção")?.trim().parse::<usize>()
            && qual <= maximo
        {
            return Ok(qual);
        }
        print!("  {}", amarelo("Escolha um número da lista."));
    }
}

/// Menu com as opções em grupos, numeradas em sequência. `0` volta (ou sai).
fn menu_grupos(nome: &str, grupos: &[(&str, Vec<String>)], zero: &str) -> io::Result<usize> {
    titulo(nome);
    let mut numero = 0;
    for (grupo, itens) in grupos {
        if !grupo.is_empty() {
            println!();
            println!("  {}", fraco(&grupo.to_uppercase()));
        }
        for item in itens {
            numero += 1;
            println!("   {}  {item}", opcao(numero));
        }
    }
    println!();
    println!("   {}  {}", opcao(0), fraco(zero));
    escolher(numero)
}

fn menu(nome: &str, itens: &[&str]) -> io::Result<usize> {
    let itens = itens.iter().map(|i| (*i).to_owned()).collect();
    menu_grupos(nome, &[("", itens)], "Voltar")
}

fn ler(rotulo: &str) -> io::Result<String> {
    print!("  {} {rotulo}: ", fraco("›"));
    io::stdout().flush()?;
    let mut linha = String::new();
    if io::stdin().read_line(&mut linha)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Entrada encerrada.",
        ));
    }
    Ok(linha.trim_end_matches(['\n', '\r']).to_owned())
}

fn numero(rotulo: &str) -> io::Result<u64> {
    ler(rotulo)?
        .trim()
        .parse()
        .map_err(|_| io::Error::other("Informe um número válido."))
}

/// Uma porta TCP (1 a 65535), conferida antes de pedir a senha.
fn porta(rotulo: &str) -> io::Result<u16> {
    u16::try_from(numero(rotulo)?)
        .ok()
        .filter(|p| *p > 0)
        .ok_or_else(|| io::Error::other("Informe uma porta entre 1 e 65535."))
}

fn perguntar_bool(rotulo: &str) -> io::Result<bool> {
    match ler(&format!("{rotulo} (s/n)"))?.trim().to_lowercase().as_str() {
        "s" | "sim" => Ok(true),
        "n" | "não" | "nao" => Ok(false),
        _ => Err(io::Error::other("Responda com s ou n.")),
    }
}

fn confirmar(pergunta: &str) -> io::Result<bool> {
    println!();
    Ok(ler(&format!("{} {}", amarelo(pergunta), fraco("(s/N)")))?
        .trim()
        .eq_ignore_ascii_case("s"))
}

// ------------------------------------------------------------------------------------------- //
// Sessão
// ------------------------------------------------------------------------------------------- //

/// O que a tela faz depois de uma ação.
enum Depois {
    /// Volta ao menu direto (a pessoa escolheu Voltar).
    Menu,
    /// Mostra o resultado até a pessoa apertar Enter.
    Pausa,
    /// O servidor vai reiniciar: o painel fecha.
    Sair,
}

/// Erros que a pessoa pode corrigir e tentar de novo, sem fechar o painel.
fn corrigivel(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::Other | io::ErrorKind::InvalidInput)
}

fn sessao(painel: &mut Painel) -> io::Result<()> {
    loop {
        let estado = painel.estado()?;
        cabecalho(&estado, "");
        if estado["situacao"]["fase"] == "iniciando" {
            println!();
            nota("Aguarde alguns instantes: o servidor está abrindo o database.");
            return Ok(());
        }
        if estado["configurado"] == false || estado["database_ok"] == false {
            let escolha = menu_grupos(
                "Primeira configuração",
                &[("", vec!["Criar database".to_owned(), "Selecionar database existente".to_owned()])],
                "Sair",
            )?;
            if escolha == 0 {
                return Ok(());
            }
            match criar_ou_selecionar(painel, escolha == 1, true) {
                // O aviso do servidor (reiniciando com o database) já foi mostrado.
                Ok(true) => return Ok(()),
                Ok(false) => continue,
                Err(e) if corrigivel(&e) => {
                    falha(&e.to_string());
                    pausar()?;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        let escolha = menu_grupos(
            "Entrar no painel",
            &[("", vec![
                "Entrar com usuário de nível 4".to_owned(),
                "Recuperar acesso do MASTER".to_owned(),
            ])],
            "Sair",
        )?;
        match escolha {
            1 => {
                println!();
                painel.login = ler("Usuário de nível 4")?.trim().to_owned();
                match painel.com_senha("entrar", json!({})) {
                    Ok(usuario) => {
                        painel.login = usuario["login"].as_str().unwrap_or(&painel.login).to_owned();
                        break;
                    }
                    Err(e) if corrigivel(&e) => {
                        falha(&e.to_string());
                        pausar()?;
                    }
                    Err(e) => return Err(e),
                }
            }
            2 => match redefinir_master(painel) {
                Ok(()) => pausar()?,
                Err(e) if corrigivel(&e) => {
                    falha(&e.to_string());
                    pausar()?;
                }
                Err(e) => return Err(e),
            },
            _ => return Ok(()),
        }
    }
    loop {
        let estado = painel.estado()?;
        cabecalho(&estado, &painel.login);
        let conexao = if estado["situacao"]["fase"] == "pausado" {
            "Retomar conexão do servidor"
        } else {
            "Pausar conexão do servidor"
        };
        let texto = |itens: &[&str]| itens.iter().map(|i| (*i).to_owned()).collect::<Vec<_>>();
        let opcao = menu_grupos(
            "Administração",
            &[
                ("Servidor", texto(&[
                    "Resumo das configurações",
                    "Situação e operações recentes",
                    "Reiniciar o servidor",
                    conexao,
                ])),
                ("Computadores e acesso", texto(&[
                    "Computadores",
                    "Código de acesso dos clientes",
                    "Portas e WEB",
                ])),
                ("Dados", texto(&[
                    "Database e senha mestra",
                    "Backup e restauração",
                    "Emissão e Cofre",
                ])),
                ("Manutenção", texto(&["Logs", "Versão e atualização"])),
            ],
            "Sair",
        )?;
        if opcao == 0 {
            return Ok(());
        }
        // Cada ação abre numa tela limpa, com a situação no topo.
        cabecalho(&estado, &painel.login);
        match acionar(painel, opcao, &estado) {
            Ok(Depois::Menu) => {}
            Ok(Depois::Pausa) => pausar()?,
            Ok(Depois::Sair) => return Ok(()),
            Err(e) if corrigivel(&e) => {
                falha(&e.to_string());
                pausar()?;
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::BrokenPipe
                        | io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::ConnectionReset
                ) =>
            {
                return Err(io::Error::other(
                    "A conexão foi encerrada. Abra o painel de novo e confira a situação antes de repetir uma alteração.",
                ));
            }
            Err(e) => return Err(e),
        }
    }
}

fn acionar(p: &mut Painel, opcao: usize, estado: &Value) -> io::Result<Depois> {
    match opcao {
        1 => resumo(p),
        2 => situacao(p),
        3 => {
            titulo("Reiniciar o servidor");
            explicar("Os computadores conectados são desconectados e precisam conectar de novo.");
            if !confirmar("Reiniciar o servidor agora?")? {
                return Ok(Depois::Menu);
            }
            p.confirmar("reiniciar", json!({}))?;
            sucesso("Reinício solicitado. Abra o painel de novo em alguns segundos.");
            Ok(Depois::Sair)
        }
        4 => {
            let pausado = estado["situacao"]["fase"] == "pausado";
            titulo(if pausado { "Retomar conexão do servidor" } else { "Pausar conexão do servidor" });
            explicar(if pausado {
                "O servidor volta a aceitar os computadores e a sincronização automática do Cofre."
            } else {
                "O servidor fica pausado: os computadores são desconectados e não conseguem conectar até a conexão ser retomada. A sincronização automática do Cofre também pausa. Os painéis continuam disponíveis."
            });
            let pergunta = if pausado { "Retomar a conexão do servidor?" } else { "Pausar o servidor e desconectar os computadores?" };
            if !confirmar(pergunta)? {
                return Ok(Depois::Menu);
            }
            let r = p.confirmar("pausar_conexao", json!({"pausado": !pausado}))?;
            if r["alterado"] == true {
                sucesso(if pausado { "Conexão do servidor retomada." } else { "Servidor pausado." });
                aviso(&r);
                return Ok(Depois::Sair);
            }
            nota("O servidor já estava nessa situação.");
            Ok(Depois::Pausa)
        }
        5 => computadores(p),
        6 => codigo_acesso(p),
        7 => portas(p),
        8 => database(p),
        9 => backup(p),
        10 => regras(p),
        11 => logs(p),
        12 => versao_e_atualizacao(p, estado),
        _ => Ok(Depois::Menu),
    }
}

// ------------------------------------------------------------------------------------------- //
// Telas
// ------------------------------------------------------------------------------------------- //

/// A versão instalada e a mais nova publicada (procura no GitHub ao abrir), com os comandos que
/// atualizam o servidor. O servidor não se troca sozinho: quem atualiza é quem administra o Docker.
fn versao_e_atualizacao(p: &mut Painel, estado: &Value) -> io::Result<Depois> {
    titulo("Versão e atualização");
    item("Versão instalada", versao(estado));
    println!();
    println!("  {}", fraco("Procurando versão nova…"));
    let consulta = p.chamar("verificar_atualizacao", json!({}));
    let r = match consulta {
        Ok(r) => r,
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Err(e),
        Err(e) => {
            falha(&format!("Não foi possível procurar a versão nova: {e}"));
            estado["atualizacao"].clone()
        }
    };
    if let Some(quando) = r["consultado_em"].as_i64() {
        item("Última procura", data_hora(Some(quando)));
    }
    if r["disponivel"] != true {
        if r["consultado_em"].is_i64() {
            sucesso("O servidor está na versão mais recente.");
        }
        explicar("O servidor procura versão nova sozinho a cada 12 horas e avisa aqui e no Painel Servidor (navegador).");
        return Ok(Depois::Pausa);
    }
    item("Versão disponível", limpo(r["versao"].as_str().unwrap_or_default()));
    if let Some(pagina) = r["pagina"].as_str() {
        item("Novidades", limpo(pagina));
    }
    println!();
    if r["docker"] == true {
        if let Some(comandos) = r["comandos"].as_array() {
            explicar("Para atualizar, faça um backup e rode, no servidor, na pasta do compose.yaml:");
            for comando in comandos.iter().filter_map(Value::as_str) {
                println!("    {}", negrito(&limpo(comando)));
            }
            println!();
            explicar("A pasta dados é mantida. Os computadores conectados são desconectados e precisam conectar de novo.");
        }
    } else {
        explicar("Baixe o pacote da versão nova na página acima.");
    }
    Ok(Depois::Pausa)
}

fn sim_nao(valor: bool) -> String {
    if valor { verde("sim") } else { fraco("não") }
}

/// Bytes em MB, com vírgula.
fn megas(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0).replace('.', ",")
}

fn data_hora(segundos: Option<i64>) -> String {
    segundos
        .filter(|s| *s > 0)
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|h| h.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_else(|| "—".to_owned())
}

fn nivel_log(chave: &str) -> &'static str {
    match chave {
        "debug" => "Debug",
        "debug_trilha" => "Debug + trilha da tela",
        _ => "Normal",
    }
}

/// Todas as configurações em uso, organizadas por assunto (só leitura).
fn resumo(p: &mut Painel) -> io::Result<Depois> {
    let e = p.estado()?;
    let logs = p.chamar("logs", json!({}))?;
    titulo("Resumo das configurações");
    let dados = config::dados()?;

    grupo("Servidor");
    let (simbolo, texto) = fase(&e["situacao"]);
    let conteiner = Path::new("/.dockerenv").exists();
    item("Versão", versao(&e));
    item("Situação", format!("{simbolo} {texto}"));
    item("Desde", data_hora(e["situacao"]["desde"].as_i64()));
    item("Plataforma", if conteiner { "Linux (contêiner Docker)" } else { "Linux" });
    item("Fuso horário", env::var("TZ").unwrap_or_else(|_| "do sistema".to_owned()));
    let relogio = limpo(e["relogio"]["resumo"].as_str().unwrap_or("ainda não conferido"));
    item("Relógio", if e["relogio"]["situacao"] == "errado" { amarelo(&relogio) } else { relogio });
    aviso(&e["relogio"]);
    item("Pasta de dados", dados.display().to_string());

    grupo("Database");
    item("Pasta", campo(&e, "database"));
    item(
        "Situação",
        if e["database_ok"] == true { verde("disponível") } else { vermelho("indisponível") },
    );

    grupo("Conexões");
    item("Porta dos clientes", e["porta"].to_string());
    item("Código de acesso", "use a opção Código de acesso dos clientes para exibir");

    grupo("WEB");
    let web = &e["painel_web"];
    let baiacu = &e["cliente_web"];
    item("Porta HTTPS", web["porta"].as_u64().unwrap_or(8444).to_string());
    item("Escuta da porta WEB", escuta_web(&e));
    let proprio = dados.join("painel-web").join("certificado.pem").is_file()
        && dados.join("painel-web").join("chave.pem").is_file();
    item(
        "Certificado HTTPS",
        if proprio { "próprio (painel-web/certificado.pem)" } else { "interno do servidor" },
    );
    item("Painel Servidor", ativado(web));
    item("Endereço do painel", limpo(&link_web(web)));
    item("Baiacu Cliente WEB", ativado(baiacu));
    item("Endereço do Baiacu", limpo(&link_baiacu(web, baiacu)));
    item("Máximo de conexões", limite_atual(baiacu).to_string());

    grupo("Computadores");
    let pcs = e["computadores"].as_array().map_or(&[][..], Vec::as_slice);
    let contar = |situacao: &str| pcs.iter().filter(|pc| pc["situacao"] == situacao).count();
    item(
        "Aprovação de novos",
        if e["aprovar"] == true { "exigida".to_owned() } else { "não exigida".to_owned() },
    );
    item("Cadastrados", pcs.len().to_string());
    item("Conectados agora", pcs.iter().filter(|pc| conectado(pc)).count().to_string());
    item("Aguardando aprovação", contar("pendente").to_string());
    item("Bloqueados", contar("bloqueado").to_string());
    let sessoes = e["atividade"]["sessoes"].as_array().map_or(0, Vec::len);
    item("Sessões de operadores", sessoes.to_string());
    item("Tolerância a quedas", tolerancia(&e["regras"]));

    grupo("Emissão e Cofre");
    let r = &e["regras"];
    item("Ambiente de emissão fixo", sim_nao(r["ambiente_fixo"] == true));
    let ambientes = match r["cofre_ambientes"].as_str().unwrap_or_default() {
        "ambos" => "produção e homologação",
        _ => "ambiente em uso",
    };
    item(
        "Sincronização automática",
        if r["cofre_automatico"] == true {
            format!("{} · {ambientes} · a cada {} min", verde("ativa"), r["cofre_intervalo"])
        } else {
            fraco("desligada")
        },
    );
    item("Sincronização manual", if r["sincronizacao_manual"] == true { "permitida".to_owned() } else { "bloqueada".to_owned() });

    grupo("Logs");
    item("Nível", nivel_log(logs["nivel"].as_str().unwrap_or_default()));
    item("Limite total", format!("{} MB", logs["max_mb"]));
    item("Retenção", format!("{} dias", logs["dias"]));
    item(
        "Ocupação",
        format!("{} em {} arquivo(s)", megas(logs["total_bytes"].as_u64().unwrap_or(0)), logs["arquivos"]),
    );
    item("Mascarar CPF, CNPJ e e-mail", sim_nao(logs["mascarar"] != false));
    item("Pasta", campo(&logs, "pasta"));
    Ok(Depois::Pausa)
}

fn situacao(p: &mut Painel) -> io::Result<Depois> {
    let e = p.estado()?;
    titulo("Situação e operações recentes");
    let (simbolo, texto) = fase(&e["situacao"]);
    item("Situação", format!("{simbolo} {texto}"));
    item("Desde", data_hora(e["situacao"]["desde"].as_i64()));
    item("Database", campo(&e, "database"));
    if let Some(sessoes) = e["atividade"]["sessoes"].as_array()
        && !sessoes.is_empty()
    {
        // A sessão traz o início do identificador do computador (os primeiros 16 bytes do mesmo
        // SHA-256 da credencial); o nome dele está no cadastro.
        let pcs = e["computadores"].as_array().map_or(&[][..], Vec::as_slice);
        let nome_do = |dispositivo: &Value| {
            let prefixo = dispositivo.as_str().unwrap_or_default();
            pcs.iter()
                .find(|pc| !prefixo.is_empty() && pc["id"].as_str().is_some_and(|id| id.starts_with(prefixo)))
                .map_or_else(|| "computador sem cadastro".to_owned(), |pc| campo(pc, "nome"))
        };
        grupo("Operadores conectados");
        for s in sessoes {
            let tarefa = s["tarefa"].as_str().map(|t| format!(" · {}", limpo(t))).unwrap_or_default();
            println!(
                "    {} {}{}",
                campo(s, "operador"),
                fraco(&format!("em {}", nome_do(&s["dispositivo"]))),
                fraco(&tarefa)
            );
        }
    }
    grupo("Operações recentes");
    let itens = e["operacoes"].as_array().map_or(&[][..], Vec::as_slice);
    if itens.is_empty() {
        println!("    {}", fraco("Ainda não há operações recentes."));
    }
    let espaco = largura().saturating_sub(22);
    for op in itens.iter().rev().take(20) {
        let hora = op["quando"]
            .as_i64()
            .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
            .map(|h| h.with_timezone(&chrono::Local).format("%d/%m %H:%M:%S").to_string())
            .unwrap_or_default();
        // Sem operador (um computador pedindo acesso, por exemplo), o sujeito é o computador.
        let mut texto = match op["operador"].as_str().map(str::trim) {
            Some(operador) if !operador.is_empty() => {
                format!("{} em {}: {}", limpo(operador), campo(op, "computador"), campo(op, "acao"))
            }
            _ => format!("Computador {}: {}", campo(op, "computador"), campo(op, "acao")),
        };
        if op["falhou"] == true {
            texto.push_str(" (falhou)");
        }
        for (i, linha) in quebrar(&texto, espaco).iter().enumerate() {
            let linha = if op["falhou"] == true { vermelho(linha) } else { linha.clone() };
            let inicio = if i == 0 { fraco(&hora) } else { " ".repeat(hora.chars().count()) };
            println!("    {inicio}  {linha}");
        }
    }
    Ok(Depois::Pausa)
}

fn portas(p: &mut Painel) -> io::Result<Depois> {
    let atual = p.estado()?;
    titulo("Portas e WEB");
    let web = &atual["painel_web"];
    let baiacu = &atual["cliente_web"];
    item("Porta dos clientes", atual["porta"].to_string());
    item(
        "Painel Servidor",
        if web["ativo"] == true { format!("{} em {}", verde("ativo"), limpo(&link_web(web))) } else { ativado(web) },
    );
    item(
        "Baiacu Cliente WEB",
        if baiacu["ativo"] == true {
            format!(
                "{} em {} · até {} conexões",
                verde("ativo"),
                limpo(&link_baiacu(web, baiacu)),
                limite_atual(baiacu)
            )
        } else {
            ativado(baiacu)
        },
    );
    item("Escuta da porta WEB", escuta_web(&atual));
    match menu("O que alterar?", &["Porta dos clientes", "Painel Servidor", "Baiacu Cliente WEB"])? {
        1 => {
            println!();
            let porta = porta("Nova porta dos clientes")?;
            nota("Os computadores conectados são desconectados. Em cada perfil de conexão, use a porta nova.");
            if !confirmar("Salvar a porta e reiniciar o servidor?")? {
                return Ok(Depois::Menu);
            }
            p.confirmar("porta", json!({"porta": porta}))?;
        }
        2 => {
            let ativo = match menu("Painel Servidor", &["Ativar ou alterar", "Desativar"])? {
                1 => true,
                2 => false,
                _ => return Ok(Depois::Menu),
            };
            let baiacu_ativo = baiacu["ativo"] == true;
            let mut endereco = texto_de(web, "endereco", "");
            let mut porta_web = u16::try_from(web["porta"].as_u64().unwrap_or(8444)).unwrap_or(8444);
            let mut caminho = texto_de(web, "caminho", config::CAMINHO_PAINEL_PADRAO);
            // O IP e a porta são da aba WEB inteira: com o Baiacu Cliente WEB ativo, eles continuam
            // valendo mesmo com o Painel Servidor desativado.
            if ativo || baiacu_ativo {
                println!();
                explicar("O IP ou domínio e a porta HTTPS valem para o Painel Servidor e para o Baiacu Cliente WEB. Vazio ou localhost: só este computador. Um IPv4 deste computador: só esse endereço. Outro IPv4 (como o IP público de uma VPS) ou um domínio: todas as redes deste computador.");
                if !ativo {
                    nota("O Painel Servidor fica desativado; o IP e a porta continuam valendo para o Baiacu Cliente WEB.");
                }
                println!();
                let pergunta = if endereco.is_empty() {
                    "IPv4 ou domínio (Enter: só este computador)".to_owned()
                } else {
                    format!("IPv4 ou domínio (Enter: {}; localhost: só este computador)", limpo(&endereco))
                };
                match ler(&pergunta)?.trim() {
                    "" => {}
                    texto => endereco = texto.to_owned(),
                }
                match ler(&format!("Porta HTTPS (Enter: {porta_web})"))?.trim() {
                    "" => {}
                    texto => {
                        porta_web = texto
                            .parse::<u16>()
                            .ok()
                            .filter(|p| *p > 0)
                            .ok_or_else(|| io::Error::other("Informe uma porta HTTPS entre 1 e 65535."))?;
                    }
                }
            }
            if ativo {
                explicar("Caminho: o que vem depois do endereço, como /admin/. Só letras minúsculas, números e hífen; / é a raiz. O do Painel Servidor e o do Baiacu Cliente WEB precisam ser diferentes.");
                match ler(&format!("Caminho do painel (Enter: {})", limpo(&caminho)))?.trim() {
                    "" => {}
                    texto => caminho = texto.to_owned(),
                }
                conferir_caminho(&caminho, &texto_de(baiacu, "caminho", config::CAMINHO_BAIACU_WEB_PADRAO))?;
            }
            if !confirmar("Salvar o Painel Servidor e reiniciar o servidor?")? {
                return Ok(Depois::Menu);
            }
            p.confirmar(
                "painel_web",
                json!({"ativo": ativo, "endereco": endereco, "porta": porta_web, "caminho": caminho}),
            )?;
            if ativo || baiacu_ativo {
                sucesso("Configuração gravada. O servidor está reiniciando.");
                let (ip, alcance) = web::escuta_do_endereco(&endereco);
                let caminho = config::normalizar_caminho(&caminho);
                if ativo {
                    nota(&format!(
                        "Painel Servidor em {}, escutando em {ip}:{porta_web} ({alcance}).",
                        web::link_painel(&endereco, porta_web, &caminho)
                    ));
                }
                if baiacu_ativo {
                    nota(&format!(
                        "Baiacu Cliente WEB em {}.",
                        web::link_painel(&endereco, porta_web, &texto_de(baiacu, "caminho", config::CAMINHO_BAIACU_WEB_PADRAO))
                    ));
                }
                nota("Confira a escuta em Resumo das configurações: se a porta estiver ocupada, o motivo aparece lá.");
                return Ok(Depois::Sair);
            }
        }
        3 => {
            let ativo = match menu("Baiacu Cliente WEB", &["Ativar ou alterar", "Desativar"])? {
                1 => true,
                2 => false,
                _ => return Ok(Depois::Menu),
            };
            let mut limite = limite_atual(baiacu);
            let mut caminho = texto_de(baiacu, "caminho", config::CAMINHO_BAIACU_WEB_PADRAO);
            if ativo {
                println!();
                explicar("O Baiacu Cliente WEB abre o Baiacu pelo navegador, sem instalar nada. Cada navegador entra como mais um computador, com usuário e senha do Baiacu, e usa o IP, a porta e o certificado HTTPS do Painel Servidor.");
                explicar("Caminho: o que vem depois do endereço, como /baiacu/. Só letras minúsculas, números e hífen; / é a raiz. O do Painel Servidor e o do Baiacu Cliente WEB precisam ser diferentes.");
                println!();
                match ler(&format!("Caminho do Baiacu (Enter: {})", limpo(&caminho)))?.trim() {
                    "" => {}
                    texto => caminho = texto.to_owned(),
                }
                conferir_caminho(&caminho, &texto_de(web, "caminho", config::CAMINHO_PAINEL_PADRAO))?;
                match ler(&format!(
                    "Máximo de conexões, de 1 a {} (Enter: {limite})",
                    config::LIMITE_WEB_MAXIMO
                ))?
                .trim()
                {
                    "" => {}
                    texto => {
                        limite = texto
                            .parse::<u16>()
                            .ok()
                            .filter(|n| (1..=config::LIMITE_WEB_MAXIMO).contains(n))
                            .ok_or_else(|| {
                                io::Error::other(format!(
                                    "Informe um máximo de 1 a {} conexões ao mesmo tempo.",
                                    config::LIMITE_WEB_MAXIMO
                                ))
                            })?;
                    }
                }
            }
            if !confirmar("Salvar o Baiacu Cliente WEB e reiniciar o servidor?")? {
                return Ok(Depois::Menu);
            }
            p.confirmar("cliente_web", json!({"ativo": ativo, "limite": limite, "caminho": caminho}))?;
            if ativo {
                sucesso("Configuração gravada. O servidor está reiniciando.");
                nota(&format!(
                    "Baiacu Cliente WEB em {}.",
                    link_caminho(web, &config::normalizar_caminho(&caminho))
                ));
                if web["ativo"] != true {
                    nota("O Painel Servidor continua desativado: só o Baiacu Cliente WEB responde na porta WEB.");
                }
                return Ok(Depois::Sair);
            }
        }
        _ => return Ok(Depois::Menu),
    }
    sucesso("Configuração gravada. O servidor está reiniciando.");
    Ok(Depois::Sair)
}

/// Confere um caminho da aba WEB antes de pedir a senha (o motor confere de novo ao gravar).
fn conferir_caminho(caminho: &str, outro: &str) -> io::Result<()> {
    let caminho = config::normalizar_caminho(caminho);
    if !config::caminho_valido(&caminho) {
        return Err(io::Error::other(
            "Use no caminho só letras minúsculas, números e hífen, como /baiacu/ ou /admin/ (ou / para a raiz).",
        ));
    }
    if caminho == config::normalizar_caminho(outro) {
        return Err(io::Error::other(
            "O caminho do Painel Servidor e o do Baiacu Cliente WEB precisam ser diferentes.",
        ));
    }
    Ok(())
}

/// Um texto do estado, ou o padrão quando falta (diferente de `campo`, que mostra "—").
fn texto_de(v: &Value, chave: &str, padrao: &str) -> String {
    limpo(v[chave].as_str().unwrap_or(padrao))
}

/// "ativo" ou "desativado", para os cartões da aba WEB.
fn ativado(cartao: &Value) -> String {
    if cartao["ativo"] == true { verde("ativo") } else { fraco("desativado") }
}

/// O máximo de conexões do Baiacu Cliente WEB.
fn limite_atual(baiacu: &Value) -> u16 {
    baiacu["limite"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .unwrap_or(config::LIMITE_WEB_PADRAO)
}

/// O endereço do Baiacu Cliente WEB: o IP e a porta do Painel Servidor, com o caminho dele.
fn link_baiacu(web: &Value, baiacu: &Value) -> String {
    link_caminho(web, baiacu["caminho"].as_str().unwrap_or(config::CAMINHO_BAIACU_WEB_PADRAO))
}

/// O link do Painel Servidor configurado (o mesmo endereço e porta em que ele escuta).
fn link_web(web: &Value) -> String {
    link_caminho(web, web["caminho"].as_str().unwrap_or("/"))
}

/// Um endereço da porta WEB (o IP e a porta do Painel Servidor), com o caminho dado.
fn link_caminho(web: &Value, caminho: &str) -> String {
    let porta = u16::try_from(web["porta"].as_u64().unwrap_or(8444)).unwrap_or(8444);
    web::link_painel(web["endereco"].as_str().unwrap_or_default(), porta, caminho)
}

/// Onde a porta WEB escuta de verdade, como o servidor informou (ou por que não conseguiu).
fn escuta_web(e: &Value) -> String {
    let escuta = &e["painel_web_escuta"];
    if let Some(erro) = escuta["erro"].as_str() {
        vermelho(&limpo(erro))
    } else if let Some(endereco) = escuta["endereco"].as_str() {
        format!("{} ({})", limpo(endereco), limpo(escuta["alcance"].as_str().unwrap_or_default()))
    } else if e["painel_web"]["ativo"] == true || e["cliente_web"]["ativo"] == true {
        fraco("iniciando")
    } else {
        fraco("não escuta (WEB desativada)")
    }
}

fn tabela_computadores(pcs: &[Value]) {
    const SITUACAO: usize = 20;
    if pcs.is_empty() {
        println!("    {}", fraco("Nenhum computador cadastrado."));
        return;
    }
    let nome_max = pcs.iter().map(|pc| campo(pc, "nome").chars().count()).max().unwrap_or(4).clamp(4, 28);
    println!(
        "    {}",
        fraco(&format!("{:>3}  {:<nome_max$}  {:<15}  {:<SITUACAO$}  Conexões", "Nº", "Nome", "IP", "Situação"))
    );
    for (i, pc) in pcs.iter().enumerate() {
        let situacao = match pc["situacao"].as_str().unwrap_or_default() {
            "pendente" => amarelo(&format!("{:<SITUACAO$}", "aguardando aprovação")),
            "bloqueado" => vermelho(&format!("{:<SITUACAO$}", "bloqueado")),
            _ if conectado(pc) => verde(&format!("{:<SITUACAO$}", "conectado")),
            _ => fraco(&format!("{:<SITUACAO$}", "desconectado")),
        };
        println!(
            "    {:>3}  {:<nome_max$}  {:<15}  {situacao}  {}",
            i + 1,
            caber(&campo(pc, "nome"), nome_max),
            caber(&campo(pc, "ip"), 15),
            pc["conexoes"]
        );
    }
}

fn computadores(p: &mut Painel) -> io::Result<Depois> {
    let estado = p.estado()?;
    let pcs = estado["computadores"].as_array().map_or(&[][..], Vec::as_slice);
    titulo("Computadores");
    tabela_computadores(pcs);
    println!();
    item(
        "Aprovação de novos",
        if estado["aprovar"] == true { "exigida".to_owned() } else { "não exigida".to_owned() },
    );
    item("Tolerância a quedas", tolerancia(&estado["regras"]));
    match menu(
        "O que fazer?",
        &[
            "Configurar a aprovação de computadores novos",
            "Liberar um computador",
            "Bloquear um computador",
            "Excluir um computador",
            "Configurar a tolerância a quedas da conexão",
        ],
    )? {
        1 => {
            println!();
            let ativa = perguntar_bool("Exigir aprovação para computadores novos?")?;
            p.confirmar("aprovacao", json!({"ativa": ativa}))?;
        }
        5 => {
            println!();
            explicar(&format!(
                "Se a conexão de um computador cair (rede instável, Wi-Fi, VPN), ele reconecta sozinho dentro deste tempo, sem perder o que estava aberto nem o resultado das operações a caminho. Depois dele, o computador volta para a tela de entrada. Reiniciar, pausar ou atualizar o servidor encerra as sessões: os computadores entram de novo. {}",
                nucleo::servidor_regras::limites_tolerancia()
            ));
            let em_minutos = match menu("Informar a tolerância em", &["Segundos", "Minutos"])? {
                1 => false,
                2 => true,
                _ => return Ok(Depois::Menu),
            };
            println!();
            let texto = ler(if em_minutos { "Minutos (como 2 ou 1,5)" } else { "Segundos (como 90)" })?;
            let segundos = nucleo::servidor_regras::ler_tolerancia(&texto, em_minutos).map_err(io::Error::other)?;
            p.confirmar("definir_regras", json!({"regras": {"tolerancia_queda": segundos}}))?;
            sucesso(&format!("Tolerância a quedas: {}.", nucleo::servidor_regras::rotulo_tolerancia(segundos)));
            return Ok(Depois::Pausa);
        }
        opcao @ (2..=4) => {
            if pcs.is_empty() {
                return Err(io::Error::other("Nenhum computador cadastrado."));
            }
            println!();
            let numero = numero("Nº do computador")? as usize;
            let pc = numero
                .checked_sub(1)
                .and_then(|i| pcs.get(i))
                .ok_or_else(|| io::Error::other("Computador inválido."))?;
            let (acao, verbo) = [("liberar", "Liberar"), ("bloquear", "Bloquear"), ("excluir", "Excluir")][opcao - 2];
            if !confirmar(&format!("{verbo} o computador {}?", campo(pc, "nome")))? {
                return Ok(Depois::Menu);
            }
            p.confirmar(acao, json!({"computador": pc["id"]}))?;
        }
        _ => return Ok(Depois::Menu),
    }
    sucesso("Alteração concluída.");
    Ok(Depois::Pausa)
}

fn codigo_acesso(p: &mut Painel) -> io::Result<Depois> {
    titulo("Código de acesso dos clientes");
    explicar("Cole este código no perfil de conexão de cada computador cliente.");
    match menu("O que fazer?", &["Exibir o código atual", "Gerar um código novo"])? {
        1 => exibir_codigo(p.chamar("codigo", json!({}))?),
        2 => {
            nota("Os computadores que usam o código atual precisarão do código novo.");
            if !confirmar("Gerar um código novo e invalidar o anterior?")? {
                return Ok(Depois::Menu);
            }
            exibir_codigo(p.confirmar("gerar_codigo", json!({}))?);
        }
        _ => return Ok(Depois::Menu),
    }
    Ok(Depois::Pausa)
}

/// Tolerância a quedas da conexão gravada nas regras (servidor antigo: sem a regra, 90 s fixos).
fn tolerancia(regras: &Value) -> String {
    nucleo::servidor_regras::rotulo_tolerancia(regras["tolerancia_queda"].as_i64().unwrap_or(90))
}

fn regras(p: &mut Painel) -> io::Result<Depois> {
    let estado = p.estado()?;
    let r = &estado["regras"];
    titulo("Emissão e Cofre");
    item("Ambiente de emissão fixo", sim_nao(r["ambiente_fixo"] == true));
    item("Sincronização automática", sim_nao(r["cofre_automatico"] == true));
    let ambientes = match r["cofre_ambientes"].as_str().unwrap_or_default() {
        "ambos" => "produção e homologação",
        _ => "ambiente em uso",
    };
    item("Ambientes do Cofre", ambientes);
    item("Intervalo", format!("{} min", r["cofre_intervalo"]));
    item("Sincronização manual", sim_nao(r["sincronizacao_manual"] == true));
    let mudancas = match menu(
        "O que alterar?",
        &[
            "Fixar o ambiente de emissão",
            "Sincronização automática do Cofre",
            "Permitir a sincronização manual",
            "Conferir o banco de notas",
        ],
    )? {
        1 => {
            println!();
            json!({"ambiente_fixo": perguntar_bool("Fixar o ambiente de emissão?")?})
        }
        2 => {
            println!();
            if perguntar_bool("Ativar a sincronização automática?")? {
                let ambientes = match menu("Ambientes do Cofre", &["Ambiente em uso", "Produção e homologação"])? {
                    1 => "atual",
                    2 => "ambos",
                    _ => return Ok(Depois::Menu),
                };
                println!();
                let opcoes: Vec<String> = r["opcoes_intervalo"]
                    .as_array()
                    .map(|l| l.iter().filter_map(Value::as_u64).map(|n| n.to_string()).collect())
                    .unwrap_or_default();
                let rotulo = match opcoes.split_last() {
                    Some((ultimo, resto)) if !resto.is_empty() => {
                        format!("Intervalo em minutos ({} ou {ultimo})", resto.join(", "))
                    }
                    _ => "Intervalo em minutos".to_owned(),
                };
                json!({"cofre_automatico": true, "cofre_ambientes": ambientes, "cofre_intervalo": numero(&rotulo)?})
            } else {
                json!({"cofre_automatico": false})
            }
        }
        3 => {
            println!();
            json!({"sincronizacao_manual": perguntar_bool("Permitir a sincronização manual?")?})
        }
        4 => {
            println!();
            let r = p.com_senha("conferir_notas", json!({}))?;
            sucesso(&campo(&r, "mensagem"));
            return Ok(Depois::Pausa);
        }
        _ => return Ok(Depois::Menu),
    };
    p.confirmar("definir_regras", json!({"regras": mudancas}))?;
    sucesso("Regras gravadas.");
    Ok(Depois::Pausa)
}

fn escolher_partes() -> io::Result<Option<&'static [&'static str]>> {
    Ok(
        match menu(
            "Conteúdo",
            &["Dados e notas", "Somente dados", "Somente notas"],
        )? {
            1 => Some(&["dados", "notas"]),
            2 => Some(&["dados"]),
            3 => Some(&["notas"]),
            _ => None,
        },
    )
}

fn backup(p: &mut Painel) -> io::Result<Depois> {
    titulo("Backup e restauração");
    explicar("O backup fica na pasta de dados do servidor. Copie com docker compose cp.");
    let qual = menu("O que fazer?", &["Fazer backup", "Restaurar um ZIP da pasta de dados"])?;
    if qual == 0 {
        return Ok(Depois::Menu);
    }
    let Some(partes) = escolher_partes()? else {
        return Ok(Depois::Menu);
    };
    println!();
    if qual == 1 {
        let r = p.com_senha("fazer_backup", json!({"partes": partes}))?;
        sucesso("Backup gravado.");
        item("Arquivo", campo(&r, "arquivo"));
        return Ok(Depois::Pausa);
    }
    let arquivo = ler("Caminho do ZIP no contêiner")?;
    if !confirmar("Restaurar as partes escolhidas e reiniciar o servidor?")? {
        return Ok(Depois::Menu);
    }
    // A senha mestra do backup só é pedida para um backup de outro database (outra instalação,
    // ou anterior a uma troca de senha mestra): o deste database abre com a chave em uso. Como
    // no Painel Servidor, ela é pedida quando o servidor diz que precisa.
    let senha = segredo("Senha de nível 4")?;
    let mut dados = json!({
        "partes": partes, "arquivo": arquivo.trim(), "senha_mestra": "",
        "login": p.login, "senha": senha.as_str(),
    });
    let r = match p.chamar("restaurar_backup", dados.clone()) {
        Err(e) if tipo_da_recusa(&e) == "SenhaMestraNecessaria" => {
            println!();
            nota(&e.to_string());
            let mestra = segredo("Senha mestra do backup")?;
            dados["senha_mestra"] = json!(mestra.as_str());
            p.chamar("restaurar_backup", dados)?
        }
        resultado => resultado?,
    };
    sucesso("Backup restaurado.");
    aviso(&r);
    Ok(Depois::Sair)
}

fn logs(p: &mut Painel) -> io::Result<Depois> {
    let r = p.chamar("logs", json!({}))?;
    titulo("Logs do servidor");
    item("Nível", nivel_log(r["nivel"].as_str().unwrap_or_default()));
    item("Limite total", format!("{} MB", r["max_mb"]));
    item("Retenção", format!("{} dias", r["dias"]));
    item(
        "Ocupação",
        format!("{} em {} arquivo(s)", megas(r["total_bytes"].as_u64().unwrap_or(0)), r["arquivos"]),
    );
    item("Mascarar CPF, CNPJ e e-mail", sim_nao(r["mascarar"] != false));
    match menu("O que fazer?", &["Ler as últimas linhas", "Configurar os logs"])? {
        1 => {
            let r = p.confirmar("baixar_log", json!({"painel": false}))?;
            let caminho = campo(&r, "arquivo");
            let mut f = File::open(&caminho)?;
            let tamanho = f.metadata()?.len();
            f.seek(SeekFrom::Start(tamanho.saturating_sub(65536)))?;
            let mut texto = Vec::new();
            f.take(65536).read_to_end(&mut texto)?;
            let texto = String::from_utf8_lossy(&texto);
            let ultimas: Vec<_> = texto.lines().rev().take(40).collect();
            grupo("Últimas linhas");
            for linha in ultimas.into_iter().rev() {
                let linha = limpo(linha);
                if linha.contains("ERROR") {
                    println!("  {}", vermelho(&linha));
                } else if linha.contains("WARNING") {
                    println!("  {}", amarelo(&linha));
                } else {
                    println!("  {linha}");
                }
            }
            println!();
            item("Arquivo", caminho);
        }
        2 => {
            // O servidor só aceita os valores da lista (os mesmos do painel).
            let opcoes = |chave: &str| {
                let lista: Vec<String> = r[chave]
                    .as_array()
                    .map(|l| l.iter().filter_map(Value::as_u64).map(|n| n.to_string()).collect())
                    .unwrap_or_default();
                match lista.split_last() {
                    Some((ultimo, resto)) if !resto.is_empty() => format!(" ({} ou {ultimo})", resto.join(", ")),
                    _ => String::new(),
                }
            };
            println!();
            let max_mb = numero(&format!("Limite total em MB{}", opcoes("opcoes_mb")))?;
            let dias = numero(&format!("Retenção em dias{}", opcoes("opcoes_dias")))?;
            let mascarar = perguntar_bool("Mascarar CPF, CNPJ e e-mail?")?;
            let nivel = match menu(
                "Nível do log",
                &["Normal", "Debug", "Debug + trilha da tela"],
            )? {
                1 => "normal",
                2 => "debug",
                3 => "debug_trilha",
                _ => return Ok(Depois::Menu),
            };
            p.confirmar(
                "configurar_logs",
                json!({"max_mb": max_mb, "dias": dias, "mascarar": mascarar, "nivel": nivel}),
            )?;
            sucesso("Configuração dos logs gravada.");
        }
        _ => return Ok(Depois::Menu),
    }
    Ok(Depois::Pausa)
}

fn database(p: &mut Painel) -> io::Result<Depois> {
    let e = p.estado()?;
    titulo("Database e senha mestra");
    item("Database em uso", campo(&e, "database"));
    let feito = match menu(
        "O que fazer?",
        &[
            "Selecionar um database existente",
            "Criar um database novo",
            "Trocar a senha mestra",
        ],
    )? {
        1 => criar_ou_selecionar(p, false, false)?,
        2 => criar_ou_selecionar(p, true, false)?,
        3 => {
            nota("A senha mestra atual deixa de valer. Guarde a nova em local seguro.");
            if !confirmar("Gerar uma senha mestra nova e reiniciar o servidor?")? {
                return Ok(Depois::Menu);
            }
            println!();
            let r = p.com_senha("trocar_senha_mestra", json!({}))?;
            mostrar_mestra(&r);
            true
        }
        _ => false,
    };
    if !feito {
        return Ok(Depois::Menu);
    }
    // O servidor reinicia (o aviso dele já foi mostrado): o painel fecha na hora, sem esperar
    // um Enter que o reinício do contêiner interromperia. A senha mestra continua na tela.
    Ok(Depois::Sair)
}

fn criar_ou_selecionar(p: &mut Painel, criar: bool, inicial: bool) -> io::Result<bool> {
    titulo(if criar { "Criar um database novo" } else { "Selecionar um database existente" });
    println!();
    let pasta = if criar {
        ler("Pasta do database novo (Enter usa a pasta padrão)")?
    } else {
        ler("Caminho da pasta database existente")?
    };
    if !criar && pasta.trim().is_empty() {
        return Err(io::Error::other("Informe a pasta database."));
    }
    let mut dados =
        json!({"pasta": if pasta.trim().is_empty() { None } else { Some(pasta.trim()) }});
    if criar {
        grupo("Conta MASTER");
        dados["nome"] = json!(ler("Nome")?);
        dados["login"] = json!(ler("Usuário (só letras)")?);
        let senha = segredo("Senha")?;
        let confirma = segredo("Confirme a senha")?;
        if *senha != *confirma {
            return Err(io::Error::other("As senhas não conferem."));
        }
        dados["senha"] = json!(senha.as_str());
        dados["confirma"] = json!(confirma.as_str());
        dados["codigo"] = json!(segredo("Código de autorização (2 letras ou números)")?.as_str());
    }
    if !confirmar("Aplicar o database e reiniciar o servidor?")? {
        return Ok(false);
    }
    let acao = if criar {
        "criar_database"
    } else {
        "selecionar_database"
    };
    let r = if inicial {
        p.chamar(acao, dados)?
    } else {
        p.confirmar(acao, dados)?
    };
    sucesso(if criar { "Database criado." } else { "Database selecionado." });
    mostrar_mestra(&r);
    Ok(true)
}

fn redefinir_master(p: &mut Painel) -> io::Result<()> {
    titulo("Recuperar acesso do MASTER");
    explicar("Use a senha mestra do database para definir uma senha nova para a conta MASTER.");
    println!();
    let mestra = segredo("Senha mestra do database")?;
    let login = ler("Novo login (Enter mantém o atual)")?;
    let nome = ler("Novo nome (Enter mantém o atual)")?;
    let senha = segredo("Nova senha do MASTER")?;
    if *senha != *segredo("Confirme a nova senha")? {
        return Err(io::Error::other("As senhas não conferem."));
    }
    p.chamar("redefinir_master", json!({
        "senha_mestra": mestra.as_str(), "nova_senha": senha.as_str(), "novo_login": login.trim(), "novo_nome": nome.trim(),
    }))?;
    sucesso("Conta MASTER recuperada. Entre com a senha nova.");
    Ok(())
}

fn mostrar_mestra(r: &Value) {
    if let Some(senha) = r["senha_mestra"].as_str() {
        grupo("Senha mestra");
        println!();
        println!("    {}", negrito(&limpo(senha)));
        println!();
        println!(
            "  {}",
            vermelho("Anote e guarde FORA do computador (papel). Ela NÃO será mostrada novamente.")
        );
    }
    aviso(r);
}

fn exibir_codigo(r: Value) {
    grupo("Código de acesso");
    println!();
    // Sozinho na linha, sem molduras: dá para selecionar e copiar inteiro.
    println!("{}", campo(&r, "codigo"));
}

fn aviso(r: &Value) {
    if let Some(aviso) = r["aviso"].as_str() {
        nota(aviso);
    }
}

fn campo(v: &Value, chave: &str) -> String {
    limpo(v[chave].as_str().unwrap_or("—"))
}

fn limpo(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .collect()
}

struct RestaurarTerminal<'a>(&'a io::Stdin, Termios);

impl Drop for RestaurarTerminal<'_> {
    fn drop(&mut self) {
        let _ = tcsetattr(self.0, OptionalActions::Now, &self.1);
    }
}

fn segredo(rotulo: &str) -> io::Result<Zeroizing<String>> {
    let stdin = io::stdin();
    let original = tcgetattr(&stdin)?;
    let mut modo = original.clone();
    modo.local_modes
        .remove(LocalModes::ECHO | LocalModes::ECHONL | LocalModes::ICANON | LocalModes::ISIG);
    modo.special_codes[SpecialCodeIndex::VMIN] = 1;
    modo.special_codes[SpecialCodeIndex::VTIME] = 0;
    tcsetattr(&stdin, OptionalActions::Now, &modo)?;
    let restaurar = RestaurarTerminal(&stdin, original);
    print!("  {} {rotulo}: ", fraco("›"));
    io::stdout().flush()?;
    let mut entrada = stdin.lock();
    let mut bytes = Zeroizing::new(Vec::new());
    let mut byte = Zeroizing::new([0]);
    let resultado = loop {
        entrada.read_exact(byte.as_mut())?;
        match byte[0] {
            b'\n' | b'\r' => break Ok(()),
            3 | 4 => {
                break Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Entrada cancelada.",
                ));
            }
            8 | 127 => while bytes.pop().is_some_and(|b| b & 0b1100_0000 == 0b1000_0000) {},
            32..=126 | 128..=255 if bytes.len() < 4096 => bytes.push(byte[0]),
            _ => {}
        }
    };
    drop(restaurar);
    println!();
    resultado?;
    let texto = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    Ok(Zeroizing::new(texto.to_owned()))
}
