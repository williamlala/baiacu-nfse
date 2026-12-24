// No Windows o servidor roda como serviço e o painel é a janela: nenhum console aparece.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{
    env,
    io::{self, IsTerminal},
    path::PathBuf,
};

#[path = "servidor/acesso.rs"]
mod acesso;
#[cfg(not(windows))]
#[path = "servidor/aviso_atualizacao.rs"]
mod aviso_atualizacao;
#[cfg(windows)]
#[path = "servidor/atualizacao.rs"]
mod atualizacao;
#[cfg(windows)]
#[path = "servidor/canal.rs"]
mod canal;
#[path = "servidor/config.rs"]
mod config;
#[path = "servidor/database.rs"]
mod database;
#[path = "servidor/motor.rs"]
mod motor;
#[path = "servidor/relogio.rs"]
mod relogio;
#[path = "servidor/web.rs"]
mod web;
#[cfg(target_os = "linux")]
#[path = "servidor/terminal.rs"]
mod terminal;
#[cfg(windows)]
#[path = "servidor/instalacao.rs"]
mod instalacao;
#[cfg(windows)]
#[path = "servidor/mensagem.rs"]
mod mensagem;
#[cfg(windows)]
#[path = "servidor/painel.rs"]
mod painel;
#[cfg(windows)]
#[path = "servidor/ponte.rs"]
mod ponte;
#[cfg(windows)]
#[path = "servidor/servico.rs"]
mod servico;
#[cfg(windows)]
#[path = "servidor/windows.rs"]
mod windows;

/// Partida pela linha de comando (Linux e contêiner), com certificado TLS e código próprios.
struct Inicializacao {
    raiz: PathBuf,
    endereco: std::net::SocketAddr,
    certificado: PathBuf,
    chave_tls: PathBuf,
    codigo: String,
    postgres: Option<String>,
}

#[cfg(windows)]
struct InstanciaServidor(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl InstanciaServidor {
    fn abrir() -> io::Result<Self> {
        use windows_sys::Win32::{
            Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError},
            System::Threading::CreateMutexW,
        };
        let nome: Vec<u16> = "Global\\BaiacuNFSe.Servidor.v1".encode_utf16().chain([0]).collect();
        // SAFETY: o nome termina em NUL e o handle fica com esta instância.
        let (handle, erro) = unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, nome.as_ptr());
            (handle, GetLastError())
        };
        if !handle.is_null() {
            let trava = Self(handle);
            if erro != ERROR_ALREADY_EXISTS {
                return Ok(trava);
            }
        } else if erro != ERROR_ACCESS_DENIED {
            return Err(io::Error::from_raw_os_error(erro as i32));
        }
        Err(io::Error::other("Já existe um Baiacu NFS-e Server em execução neste computador."))
    }
}

#[cfg(windows)]
impl Drop for InstanciaServidor {
    fn drop(&mut self) {
        // SAFETY: este objeto é o único proprietário do handle.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

fn url_postgres() -> io::Result<Option<String>> {
    match env::var("BAIACU_POSTGRES_URL") {
        Ok(url) => Ok(Some(url)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(_) => Err(io::Error::other("Configuração PostgreSQL inválida.")),
    }
}

/// Modos do Windows: serviço, painel, ponte do painel e instalação.
#[cfg(windows)]
fn modo_windows(args: &[std::ffi::OsString]) -> Option<Result<(), Box<dyn std::error::Error>>> {
    let opcao = match args {
        [] => "--painel",
        [opcao] => opcao.to_str()?,
        _ => return None,
    };
    let resultado: Result<(), Box<dyn std::error::Error>> = match opcao {
        "--servico" => logs(config::logs())
            .map_err(Into::into)
            .and_then(|()| servico::executar().map_err(Into::into)),
        "--painel" => painel::abrir().map_err(Into::into),
        "--painel-ponte" => logs(config::logs_painel()).map_err(Into::into).and_then(|()| ponte::executar()),
        "--instalar" => logs(config::logs()).map_err(Into::into).and_then(|()| instalacao::instalar()),
        "--parar-servico" => logs(config::logs()).map_err(Into::into).and_then(|()| instalacao::parar()),
        "--desinstalar" => logs(config::logs()).map_err(Into::into).and_then(|()| instalacao::desinstalar()),
        _ => return None,
    };
    if let Err(erro) = &resultado {
        nucleo::registro::erro("servidor", &format!("{opcao}: {erro}"));
        nucleo::registro::sincronizar();
        // Só quem abriu o painel vê uma janela de erro. Instalação e serviço rodam sem ninguém
        // na tela (inclusive em atualizações silenciosas): o erro vai para o log e o código de
        // saída avisa o instalador.
        if opcao == "--painel" {
            mensagem::erro(&erro.to_string());
        }
    }
    Some(resultado)
}

/// Os logs do servidor vão para a pasta de logs dele (as tabelas tributárias baixadas também,
/// e não ao lado do database escolhido, onde o serviço pode não ter permissão de gravar).
fn logs(pasta: io::Result<PathBuf>) -> io::Result<()> {
    let pasta = pasta?;
    // SAFETY: ainda não há outras threads; nada lê o ambiente ao mesmo tempo.
    unsafe { env::set_var("NFSE_LOG_DIR", &pasta) };
    nucleo::registro::definir_pasta_logs_servidor(pasta);
    Ok(())
}

/// O servidor no Linux (contêiner): o mesmo motor do serviço do Windows, com a aba WEB (Painel
/// Servidor e Baiacu Cliente WEB). Para limpo com SIGTERM (`docker stop`) ou Ctrl+C. Quando a
/// configuração muda pelo painel (navegador ou terminal), sai com o código 3 e a política de
/// reinício do contêiner o traz de volta.
#[cfg(not(windows))]
fn servir_linux() -> Result<(), Box<dyn std::error::Error>> {
    let dados = config::dados()?;
    std::fs::create_dir_all(&dados)?;
    let trava = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(dados.join("servidor.lock"))?;
    trava.try_lock().map_err(|e| {
        io::Error::other(format!("Não foi possível reservar a pasta de dados do servidor: {e}"))
    })?;
    logs(config::logs())?;
    let (parar, encerramento) = tokio::sync::watch::channel(false);
    std::thread::spawn(move || {
        let Ok(execucao) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
            return;
        };
        execucao.block_on(async {
            use tokio::signal::unix::{SignalKind, signal};
            let (Ok(mut termino), Ok(mut interrupcao)) =
                (signal(SignalKind::terminate()), signal(SignalKind::interrupt()))
            else {
                return;
            };
            tokio::select! {
                _ = termino.recv() => {}
                _ = interrupcao.recv() => {}
            }
            parar.send_replace(true);
        });
    });
    eprintln!(
        "Baiacu NFS-e Server {} (dados em {})",
        nucleo::atualizacao::VERSAO,
        config::dados()?.display()
    );
    aviso_atualizacao::iniciar();
    let fim = motor::rodar(encerramento, |_| Ok(()), || Ok(()))?;
    nucleo::registro::info("servidor", "servico=encerrado");
    nucleo::registro::sincronizar();
    if fim == motor::Fim::Reiniciar {
        eprintln!("Configuração alterada: reiniciando.");
        std::process::exit(3);
    }
    Ok(())
}

/// O texto de `--help`: todas as opções aceitas e os padrões em vigor. Mude junto com as opções,
/// os padrões (`config.rs`, `servidor_regras.rs`) e o painel de terminal.
fn ajuda() -> String {
    #[cfg(windows)]
    const SISTEMA: &str = concat!(
        "Windows (Baiacu NFS-e Server instalado; o instalador configura o serviço e o painel):\n",
        "  baiacu_servico.exe                    Abre o painel do servidor (pede permissão de administrador).\n",
        "  baiacu_servico.exe --painel           O mesmo.\n",
        "  baiacu_servico.exe --servico          Usado pelo serviço BaiacuNFSeServer.\n",
        "  baiacu_servico.exe --instalar         Usados pelo instalador e pela desinstalação:\n",
        "  baiacu_servico.exe --parar-servico      registram, param ou removem o serviço.\n",
        "  baiacu_servico.exe --desinstalar\n",
        "  Dados, configuração e logs: ProgramData\\Baiacu NFS-e Server.\n",
    );
    #[cfg(windows)]
    const EXE: &str = "baiacu_servico.exe";
    #[cfg(windows)]
    const INTERNOS: &str = "--painel-ponte, --database";
    #[cfg(not(windows))]
    const SISTEMA: &str = concat!(
        "Linux (contêiner):\n",
        "  baiacu-servidor --servir              Inicia o servidor. Para com SIGTERM (docker stop) ou Ctrl+C;\n",
        "                                        sai com o código 3 para reiniciar quando a configuração muda.\n",
        "  baiacu-servidor --painel-terminal     Administração pelo terminal (o mesmo que baiacu-painel).\n",
        "  Dados, configuração e logs: BAIACU_DADOS (padrão /dados).\n",
    );
    #[cfg(not(windows))]
    const EXE: &str = "baiacu-servidor";
    #[cfg(not(windows))]
    const INTERNOS: &str = "--database";
    format!(
        concat!(
            "Baiacu NFS-e Server {versao}\n\n",
            "  --version                             Mostra a versão.\n",
            "  --help, -h                            Mostra esta ajuda.\n\n",
            "{sistema}\n",
            "Ferramentas (Windows e Linux):\n",
            "  {exe} <pasta de dados> <IP:porta> <certificado PEM> <chave TLS PEM>\n",
            "                                        Servidor avulso, sem painel; exige BAIACU_CODIGO_CONEXAO.\n",
            "  {exe} --importar-postgres <cópia SQLCipher>\n",
            "                                        Importa a cópia para o PostgreSQL de BAIACU_POSTGRES_URL;\n",
            "                                        a senha mestra vem pela entrada padrão.\n",
            "  {exe} --preparar-emissao-piloto <prestador> <série> <último número>\n",
            "                                        Prepara a série de homologação no PostgreSQL.\n",
            "  Internos (o próprio servidor usa): {internos}.\n\n",
            "Padrões:\n",
            "  Porta dos clientes {porta}.\n",
            "  WEB (painel: Configurações do servidor > WEB; terminal: Portas e WEB), porta HTTPS {porta_web}:\n",
            "    Painel Servidor (o painel pelo navegador): {web}, no caminho {caminho_painel}.\n",
            "    Baiacu Cliente WEB (o Baiacu pelo navegador): desativado, no caminho {caminho_baiacu}, com até {limite_web}\n",
            "    conexões ao mesmo tempo (máximo de conexões: de 1 a {limite_web_maximo}). Usa o IP e a porta do Painel Servidor.\n",
            "  Tolerância a quedas da conexão: {tolerancia}, de {tolerancia_minima} a {tolerancia_maxima} (painel: Servidor > Conexão; terminal: Computadores).\n\n",
            "Variáveis de ambiente:\n",
            "  BAIACU_DADOS           Linux: pasta de dados (padrão /dados).\n",
            "  BAIACU_PAINEL_WEB      Pasta do painel para o navegador (padrão: painel-web ao lado do executável).\n",
            "  BAIACU_WEB             Pasta do Baiacu para o navegador (padrão: baiacu-web ao lado do executável).\n",
            "  BAIACU_CODIGO_CONEXAO  Código de acesso dos clientes no servidor avulso.\n",
            "  BAIACU_POSTGRES_URL    Banco PostgreSQL do servidor avulso e das ferramentas.\n",
            "  BAIACU_POSTGRES_CA     Certificado da autoridade que assina o TLS do PostgreSQL.\n",
            "  BAIACU_SERVER_DEBUG    =1 grava o diagnóstico do servidor e =0 não grava, qualquer que seja o nível do log.",
        ),
        versao = nucleo::atualizacao::VERSAO,
        sistema = SISTEMA,
        exe = EXE,
        internos = INTERNOS,
        porta = config::PORTA_PADRAO,
        porta_web = config::PORTA_WEB_PADRAO,
        web = if cfg!(windows) { "desativado até ser ativado no painel" } else { "ativado" },
        caminho_painel = config::CAMINHO_PAINEL_PADRAO,
        caminho_baiacu = config::CAMINHO_BAIACU_WEB_PADRAO,
        limite_web = config::LIMITE_WEB_PADRAO,
        limite_web_maximo = config::LIMITE_WEB_MAXIMO,
        tolerancia = nucleo::servidor_regras::rotulo_tolerancia(nucleo::servidor_regras::TOLERANCIA_PADRAO),
        tolerancia_minima = nucleo::servidor_regras::rotulo_tolerancia(nucleo::servidor_regras::TOLERANCIA_MINIMA),
        tolerancia_maxima = nucleo::servidor_regras::rotulo_tolerancia(nucleo::servidor_regras::TOLERANCIA_MAXIMA),
    )
}

/// Erros saem como frase (no terminal e no `docker compose logs`), nunca no formato de depuração
/// do Rust (`Error: Custom { kind: Other, ... }`).
fn main() -> std::process::ExitCode {
    match executar() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(erro) => {
            eprintln!("{erro}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn executar() -> Result<(), Box<dyn std::error::Error>> {
    let mut linha = env::args_os();
    let executavel = linha.next();
    let args: Vec<_> = linha.collect();
    #[cfg(target_os = "linux")]
    if (args.is_empty() && executavel.as_deref().and_then(|p| std::path::Path::new(p).file_name())
        .is_some_and(|nome| nome == "baiacu-painel"))
        || matches!(args.as_slice(), [opcao] if opcao == "--painel-terminal")
    {
        return terminal::executar();
    }
    #[cfg(not(target_os = "linux"))]
    let _ = executavel;
    if let [opcao] = args.as_slice() {
        // Criar ou conferir um database num processo à parte (ver database.rs).
        if opcao == "--database" {
            return database::executar_processo();
        }
        #[cfg(not(windows))]
        if opcao == "--servir" {
            return servir_linux();
        }
    }
    #[cfg(windows)]
    if let Some(resultado) = modo_windows(&args) {
        return resultado;
    }
    if let [opcao] = args.as_slice() {
        if opcao == "--version" {
            println!("Baiacu NFS-e Server {}", nucleo::atualizacao::VERSAO);
            return Ok(());
        }
        if opcao == "--help" || opcao == "-h" {
            println!("{}", ajuda());
            return Ok(());
        }
    }
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?
        .block_on(linha_de_comando(args))
}

async fn linha_de_comando(args: Vec<std::ffi::OsString>) -> Result<(), Box<dyn std::error::Error>> {
    if let [modo, prestador, serie, ultimo] = args.as_slice()
        && modo == "--preparar-emissao-piloto"
    {
        let url = env::var("BAIACU_POSTGRES_URL")?;
        let prestador = prestador.to_string_lossy().into_owned();
        let serie = serie.to_string_lossy().into_owned();
        let ultimo = ultimo.to_string_lossy().parse::<i64>()?;
        let registrado = tokio::task::spawn_blocking(move || {
            nucleo::servidor_postgres::preparar_emissao_piloto(&url, &prestador, &serie, ultimo)
        })
        .await??;
        println!("Série de homologação preparada. Último número registrado: {registrado}.");
        return Ok(());
    }
    if let [modo, origem] = args.as_slice()
        && modo == "--importar-postgres"
    {
        let url = env::var("BAIACU_POSTGRES_URL")?;
        let origem = PathBuf::from(origem).canonicalize()?;
        if io::stdin().is_terminal() {
            return Err(io::Error::other(
                "Forneça a senha mestra pela entrada padrão a partir de um prompt protegido.",
            )
            .into());
        }
        return tokio::task::spawn_blocking(move || {
            nucleo::caminhos::definir_raiz(origem);
            let mut senha = String::new();
            io::stdin().read_line(&mut senha)?;
            let sal = nucleo::banco::sal_do_arquivo(None);
            if sal.len() != 16 {
                return Err(io::Error::other("A cópia SQLCipher está indisponível.").into());
            }
            let chave =
                nucleo::chaves::chave_da_mestra(senha.trim_end_matches(['\r', '\n']), &sal)?;
            if !nucleo::banco::destrancar(&chave) {
                return Err(io::Error::other("Senha mestra ou cópia de origem inválida.").into());
            }
            nucleo::servidor_postgres::importar_piloto(&url)?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })
        .await?
        .map_err(|e| e as Box<dyn std::error::Error>);
    }
    let [raiz, endereco, certificado, chave_tls] = args.as_slice() else {
        return Err(io::Error::other(
            "Uso: baiacu-servidor <pasta de dados> <IP:porta> <certificado PEM> <chave TLS PEM>",
        )
        .into());
    };
    servir(Inicializacao {
        raiz: PathBuf::from(raiz),
        endereco: endereco.to_string_lossy().parse()?,
        certificado: PathBuf::from(certificado),
        chave_tls: PathBuf::from(chave_tls),
        codigo: env::var("BAIACU_CODIGO_CONEXAO")?,
        postgres: url_postgres()?,
    })
    .await
}

async fn servir(configuracao: Inicializacao) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    let _instancia = InstanciaServidor::abrir()?;
    let Inicializacao { raiz, endereco, certificado, chave_tls, codigo, postgres } = configuracao;
    if codigo.len() < 24 || !codigo.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(io::Error::other(
            "Informe um código de conexão ASCII com ao menos 24 caracteres e sem espaços.",
        )
        .into());
    }
    let tls = nucleo::servidor::tls(&certificado, &chave_tls).map_err(|_| {
        io::Error::other("Confira os arquivos PEM do certificado TLS e da chave privada.")
    })?;
    nucleo::caminhos::definir_raiz(raiz.canonicalize().map_err(|e| {
        io::Error::other(format!("Não foi possível abrir a pasta de dados: {e}"))
    })?);
    nucleo::registro::registrar_panicos();
    if postgres.is_none() && nucleo::banco::estado() != "cifrado" {
        nucleo::registro::aviso("servidor", "partida=base_ausente_ou_inacessivel");
        return Err(io::Error::other(
            "Não foi possível abrir database\\dados.db. Use uma base do Baiacu já inicializada e acessível.",
        )
        .into());
    }
    let pg = if let Some(url) = postgres {
        Some(
            tokio::task::spawn_blocking(move || nucleo::servidor_postgres::BancoPostgres::abrir(&url))
                .await?
                .map_err(|_| {
                    io::Error::other("Não foi possível abrir o PostgreSQL. Confira o endereço e as credenciais.")
                })?,
        )
    } else {
        None
    };
    let listener = tokio::net::TcpListener::bind(endereco).await.map_err(|erro| {
        nucleo::registro::aviso("servidor", &format!("partida=escuta_indisponivel tipo={:?}", erro.kind()));
        io::Error::other(format!("Não foi possível escutar em {endereco}. Confira o IP e se a porta está livre."))
    })?;
    eprintln!("Baiacu Server ouvindo em {}", listener.local_addr()?);
    if let Some(pg) = pg {
        nucleo::servidor::servir_postgres(listener, tls, &codigo, pg).await
    } else {
        nucleo::servidor::servir(listener, tls, &codigo).await
    }
}
