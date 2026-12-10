//! Atualização autenticada por assinatura Ed25519 e SHA-256.
//!
//! Cada versão publicada traz um catálogo assinado (`Baiacu-NFS-e-<versão>-release.json`) que
//! diz o arquivo de cada função (atualização, portátil, instaladores), com a impressão digital,
//! e a versão mínima do instalador. O programa só procura pelo nome do catálogo; os outros nomes
//! vêm de dentro dele. Dois caminhos:
//! - simples: o pacote do botão, preparado e instalado pelo serviço atualizador na instalação
//!   compartilhada (sem pedir permissão) ou pelo atualizador sem privilégios na portátil;
//! - completo (`pelo_instalador`): o instalador da versão, com permissão de administrador,
//!   quando o catálogo pede um instalador mais novo que o último rodado nesta instalação, ou
//!   para concluir uma atualização feita pelo botão (`instalacao_incompleta`).
//!
//! REGRA DE COMPATIBILIDADE (vale para toda versão nova): o pacote do botão NÃO troca a pasta
//! `service/`. Quem atualiza pelo botão continua com o atualizador da versão em que rodou o
//! instalador pela última vez — no pior caso, o da 1.0.0.2 — até rodar um instalador. Então:
//! 1. `Baiacu NFS-e.exe --baiacu-validar-inicializacao` tem de sair com o código 42 (main.dart);
//! 2. os argumentos e o formato do pacote não mudam (raiz "Baiacu NFS-e/", release-version.txt,
//!    data/app.so, data/dll/nucleo.dll, .sha256 e .sig.json com o manifesto v1, cujo rótulo é
//!    sempre `Baiacu-NFS-e-<versão>-windows.zip`). O nome do anexo mudou na 1.1.0, a ponte: até
//!    ela, o pacote era o `-windows.zip`, que o serviço atualizador instalado até a 1.0.0.9 baixa
//!    pelo nome exato. A 1.1.0 publica os dois (`atualizacao` e `portatil` no catálogo), pede o
//!    instalador uma vez (INSTALADOR_MINIMO) e traz o serviço que lê o catálogo. Depois dela, só
//!    o `-x64-portable.zip`: a 1.0.0.8 e a 1.0.0.9 não enxergam essas versões (só conhecem
//!    `atualizacao`) e passam pela 1.1.0, que nunca pode sair do GitHub; os programas até a 1.0.0.7
//!    pegam o primeiro .zip da release;
//! 3. nada pode depender só do que o instalador cria (serviço de dados, ACLs, marcadores
//!    novos): sem o serviço, o programa abre no modo antigo e pede para concluir a atualização.
//! Testar sempre com NFSe/temp/testes/rodar_ensaio_atualizador.py antes de publicar.
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use baiacu_atualizador::Catalog;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::caminhos;
use crate::despacho::Avisar;
use crate::erro::{Erro, Res};
use crate::rede::{Sessao, Tempo};

/// Versão deste programa. `compilar_exe.py` confere que é a mesma do `pubspec.yaml`.
pub const VERSAO: &str = "1.1.1.1";
/// Versão mínima do instalador para esta versão funcionar por inteiro. Uma instalação cujo último
/// instalador é anterior (ou que veio pelo botão de uma versão sem o registro, como a 1.0.0.7)
/// pede, uma vez, para concluir a atualização pelo instalador. `compilar_exe.py` grava este
/// valor no catálogo da release: quem instalou antes dele recebe a versão pelo instalador.
/// 1.1.0: troca o serviço atualizador pelo que acha o pacote no catálogo (o `-x64-portable.zip`).
pub const INSTALADOR_MINIMO: &str = "1.1.0";
/// Repositório onde saem as versões novas (dono/nome).
pub const REPOSITORIO: &str = "williamlala/baiacu-nfse";
/// Nome do executável do programa empacotado.
pub const NOME_EXE: &str = "Baiacu NFS-e.exe";
/// Pasta (sob a raiz) onde a versão nova é baixada e preparada.
const PASTA: &str = "atualizacao";
const CHAVE_META: &str = "atualizacao";
const IDENTIFICACAO: &str = "Baiacu-NFS-e (atualizacao)";
/// Intervalos da procura automática que o usuário pode escolher (horas). 0 = só ao abrir o
/// programa: a cada login, sem procurar de novo com o programa aberto.
pub const OPCOES_INTERVALO: [u32; 4] = [0, 1, 6, 24];
/// "Ao abrir o programa".
pub const AO_ABRIR: u32 = 0;
/// Intervalo padrão: uma vez por dia.
const INTERVALO_PADRAO: u32 = 24;

fn erro(msg: impl Into<String>) -> Erro {
    Erro::valor(msg.into())
}

// --------------------------------------------------------------------------------------------- //
// Versões
// --------------------------------------------------------------------------------------------- //
/// "v0.9.1" / "0.9.1" -> [0, 9, 1]. Partes que não são número valem 0.
pub fn partes(versao: &str) -> Vec<u64> {
    versao
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['.', '-', '+'])
        .take(4)
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// `nova` é mais recente que `atual`?
pub fn mais_nova(nova: &str, atual: &str) -> bool {
    let (mut a, mut b) = (partes(nova), partes(atual));
    a.resize(4, 0);
    b.resize(4, 0);
    a > b
}

// --------------------------------------------------------------------------------------------- //
// Estado (lembrado no banco)
// --------------------------------------------------------------------------------------------- //
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Estado {
    /// Procurar versão nova sozinho (ao entrar no programa).
    pub automatica: bool,
    /// Última verificação (RFC 3339).
    pub ultima: String,
    /// Versão que o usuário mandou pular.
    pub pular: String,
    /// De quantas em quantas horas a procura automática consulta o GitHub (1, 6 ou 24), ou
    /// 0 para procurar a cada abertura do programa.
    pub intervalo_horas: u32,
    /// `ETag` da última resposta 200 do GitHub: a próxima consulta é condicional
    /// (If-None-Match) e um 304 não conta no limite de 60 consultas por hora sem login.
    pub etag: String,
    /// A resposta (JSON da release) que acompanha o `etag`, reaproveitada no 304.
    pub cache: String,
}

// Padrão explícito: um estado gravado pela 1.0.0.4 não tem `intervalo_horas`, e o 0 do Rust
// passaria a valer "ao abrir o programa". Sem escolha, continua uma vez por dia.
impl Default for Estado {
    fn default() -> Self {
        Estado {
            automatica: true,
            ultima: String::new(),
            pular: String::new(),
            intervalo_horas: INTERVALO_PADRAO,
            etag: String::new(),
            cache: String::new(),
        }
    }
}

impl Estado {
    pub fn intervalo(&self) -> u32 {
        if OPCOES_INTERVALO.contains(&self.intervalo_horas) {
            self.intervalo_horas
        } else {
            INTERVALO_PADRAO
        }
    }
}

/// Atualizado pelo botão a partir da 1.0.0.2: instalação em Program Files sem o serviço
/// "Baiacu NFSe - Dados" (o pacote do botão não registra serviços). Funciona no modelo antigo,
/// com os bancos abertos no próprio processo, até alguém rodar o instalador.
pub fn modo_antigo() -> bool {
    #[cfg(windows)]
    {
        caminhos::instalado_compartilhado() && !crate::dados_windows::servico_registrado()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn ler() -> Estado {
    serde_json::from_str(&crate::preferencias_locais::meta(CHAVE_META).unwrap_or_default())
        .unwrap_or_default()
}

fn alterar_estado(alterar: impl FnOnce(&mut Estado)) -> Res<Estado> {
    // A procura de atualizações é desta instalação: o estado fica nas preferências dela.
    let mut estado = Estado::default();
    crate::preferencias_locais::alterar(CHAVE_META, |texto| {
        estado = serde_json::from_str(texto).unwrap_or_default();
        alterar(&mut estado);
        *texto = serde_json::to_string(&estado)?;
        Ok(())
    })?;
    Ok(estado)
}

// A configuração continua disponível durante a consulta. Só as consultas concorrem por esta trava.
static CONSULTA: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn guardar_consulta(antes: &Estado, depois: &Estado, ultima: Option<String>) -> Res<Estado> {
    alterar_estado(|atual| {
        if atual.etag == antes.etag && atual.cache == antes.cache {
            atual.etag.clone_from(&depois.etag);
            atual.cache.clone_from(&depois.cache);
        }
        if let Some(data) = ultima {
            if atual.ultima < data {
                atual.ultima = data;
            }
        }
    })
}

pub fn estado() -> Res<Value> {
    let e = ler();
    Ok(json!({
        "versao": VERSAO,
        "automatica": e.automatica,
        "ultima": e.ultima,
        "pular": e.pular,
        "intervalo_horas": e.intervalo(),
        "opcoes_intervalo": OPCOES_INTERVALO,
        "instalavel": instalado().is_some(),
        "instalacao_incompleta": instalacao_incompleta(),
        "pagina_projeto": format!("https://github.com/{REPOSITORIO}"),
    }))
}

pub fn configurar(
    automatica: Option<bool>,
    pular: Option<&str>,
    intervalo_horas: Option<u32>,
) -> Res<Value> {
    if intervalo_horas.is_some_and(|h| !OPCOES_INTERVALO.contains(&h)) {
        return Err(erro("Intervalo de procura inválido."));
    }
    alterar_estado(|e| {
        if let Some(v) = automatica {
            e.automatica = v;
        }
        if let Some(p) = pular {
            e.pular = p.trim().to_string();
        }
        if let Some(h) = intervalo_horas {
            e.intervalo_horas = h;
        }
    })?;
    estado()
}

/// É hora de procurar? Com "ao abrir o programa", só na entrada (`ao_entrar`), sempre. Com
/// intervalo, quando ele já passou desde a última procura (sem data válida: sim), seja na
/// entrada, seja com o programa aberto.
pub fn hora_de_procurar(e: &Estado, agora: chrono::DateTime<chrono::Utc>, ao_entrar: bool) -> bool {
    if e.intervalo() == AO_ABRIR {
        return ao_entrar;
    }
    chrono::DateTime::parse_from_rfc3339(&e.ultima)
        .map(|d| {
            agora.signed_duration_since(d) >= chrono::Duration::hours(i64::from(e.intervalo()))
        })
        .unwrap_or(true)
}

// --------------------------------------------------------------------------------------------- //
// Releases publicadas e o catálogo de cada uma
// --------------------------------------------------------------------------------------------- //
fn sessao(segundos: f64) -> Res<Sessao> {
    Sessao::nova(
        None,
        Tempo {
            conectar: 8.0,
            ler: segundos,
        },
        IDENTIFICACAO,
        false,
    )
}

/// Aviso (não é erro) quando o projeto ainda não publicou nenhuma versão.
pub const SEM_PUBLICACAO: &str = "Ainda não há nenhuma versão publicada para download.";

const LISTA_RELEASES: &str = "releases?per_page=20";
/// Quantos catálogos uma procura baixa, no máximo, até achar a versão do que procura.
const MAX_CATALOGOS: usize = 5;

/// Mensagem do limite do GitHub, com a hora em que ele libera de novo (x-ratelimit-reset).
fn limite_github(r: &crate::rede::Resposta) -> Erro {
    let libera = r
        .cabecalho("x-ratelimit-reset")
        .and_then(|v| v.trim().parse::<i64>().ok())
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string());
    erro(match libera {
        Some(h) => format!(
            "O GitHub limitou as consultas deste endereço de internet (60 por hora). Tente de novo depois das {h}."
        ),
        None => "O GitHub limitou as consultas por agora. Tente de novo daqui a uma hora.".into(),
    })
}

/// GET na API do GitHub do repositório. Devolve as respostas 200, 304 e 404; as outras viram erro.
fn api(caminho: &str, etag: &str) -> Res<crate::rede::Resposta> {
    let url = format!("https://api.github.com/repos/{REPOSITORIO}/{caminho}");
    let mut cabecalhos = vec![
        ("Accept", "application/vnd.github+json"),
        ("X-GitHub-Api-Version", "2022-11-28"),
    ];
    if !etag.is_empty() {
        cabecalhos.push(("If-None-Match", etag));
    }
    let r = sessao(20.0)?.get(&url, &cabecalhos)?;
    match r.status {
        200 | 304 | 404 => Ok(r),
        403 | 429 => Err(limite_github(&r)),
        s => Err(erro(format!("O GitHub respondeu {s} ao procurar a versão nova."))),
    }
}

/// A lista das últimas releases, ou `None` se o projeto ainda não publicou nenhuma. Com `cache`,
/// a consulta é condicional: com o `ETag` guardado, o GitHub responde 304 quando nada mudou (sem
/// gastar o limite) e a resposta guardada é reaproveitada. O estado volta com o novo
/// `ETag`/cache; quem chama grava.
pub fn lista_releases(mut cache: Option<&mut Estado>) -> Res<Option<Value>> {
    let etag = cache
        .as_deref()
        .filter(|e| !e.cache.is_empty())
        .map(|e| e.etag.clone())
        .unwrap_or_default();
    let r = api(LISTA_RELEASES, &etag)?;
    match r.status {
        200 => {
            let v = r
                .json()
                .filter(Value::is_array)
                .ok_or_else(|| erro("Resposta do GitHub ilegível."))?;
            if let Some(e) = cache.as_deref_mut() {
                e.etag = r.cabecalho("etag").unwrap_or("").trim().to_string();
                e.cache = if e.etag.is_empty() { String::new() } else { v.to_string() };
            }
            Ok(Some(v))
        }
        304 => match cache.as_deref_mut() {
            Some(e) => match serde_json::from_str::<Value>(&e.cache) {
                Ok(v) if v.is_array() => Ok(Some(v)),
                _ => {
                    // Cache estragado: a próxima consulta vai sem condição.
                    e.etag.clear();
                    e.cache.clear();
                    Err(erro("Resposta guardada do GitHub ilegível. Procure de novo."))
                }
            },
            None => Err(erro("Resposta do GitHub ilegível.")),
        },
        _ => {
            if let Some(e) = cache.as_deref_mut() {
                e.etag.clear();
                e.cache.clear();
            }
            Ok(None)
        }
    }
}

/// "v1.0.0.8" -> "1.0.0.8".
fn versao_da_tag(r: &Value) -> String {
    r["tag_name"]
        .as_str()
        .unwrap_or("")
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string()
}

fn anexo<'a>(r: &'a Value, nome: &str) -> Option<&'a Value> {
    r["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"].as_str() == Some(nome))
}

/// As releases com catálogo (sem rascunhos e pré-lançamentos), da mais nova para a mais antiga.
/// O nome do catálogo é o único nome fixo de uma release; os outros vêm de dentro dele.
pub fn candidatas(lista: &Value) -> Vec<&Value> {
    let mut v: Vec<&Value> = lista
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter(|r| !r["prerelease"].as_bool().unwrap_or(false))
        .filter(|r| anexo(r, &baiacu_atualizador::catalog_name(&versao_da_tag(r))).is_some())
        .collect();
    v.sort_by(|a, b| {
        let (a, b) = (versao_da_tag(a), versao_da_tag(b));
        if mais_nova(&a, &b) {
            std::cmp::Ordering::Less
        } else if mais_nova(&b, &a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    v
}

/// Um arquivo de uma versão publicada: o anexo da release, com a impressão digital do catálogo.
#[derive(Debug, Clone, PartialEq)]
pub struct Arquivo {
    pub nome: String,
    pub url: String,
    pub sha256: String,
    pub tamanho: u64,
}

/// Uma versão publicada, com o catálogo já conferido.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub versao: String,
    pub pagina: String,
    pub catalogo: Catalog,
    /// Anexos da release: nome -> (endereço, tamanho).
    anexos: BTreeMap<String, (String, u64)>,
}

/// A release da API com o catálogo conferido dela.
pub fn release_de(v: &Value, catalogo: Catalog) -> Release {
    let anexos = v["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            Some((
                a["name"].as_str()?.to_string(),
                (
                    a["browser_download_url"].as_str()?.to_string(),
                    a["size"].as_u64().unwrap_or(0),
                ),
            ))
        })
        .collect();
    Release {
        versao: catalogo.version.clone(),
        pagina: v["html_url"].as_str().unwrap_or("").to_string(),
        catalogo,
        anexos,
    }
}

impl Release {
    /// O arquivo de uma função do catálogo (`FILE_UPDATE`, `FILE_INSTALLER`...).
    pub fn arquivo(&self, funcao: &str) -> Res<Arquivo> {
        let f = self.catalogo.file(funcao).ok_or_else(|| {
            erro(format!(
                "A versão {} foi publicada sem {}.",
                self.versao,
                descrever(funcao)
            ))
        })?;
        let (url, tamanho) = self.anexo(&f.name)?;
        Ok(Arquivo {
            nome: f.name.clone(),
            url,
            sha256: f.sha256.to_ascii_lowercase(),
            tamanho: if f.size > 0 { f.size } else { tamanho },
        })
    }

    /// O pacote do botão (desde a 1.1.0, o `-x64-portable.zip`; antes, o `-windows.zip`).
    pub fn pacote(&self) -> Res<Arquivo> {
        let funcao = baiacu_atualizador::PACKAGE_ROLES
            .into_iter()
            .find(|f| self.catalogo.file(f).is_some())
            .unwrap_or(baiacu_atualizador::FILE_UPDATE);
        self.arquivo(funcao)
    }

    /// Endereço e tamanho de um anexo pelo nome.
    pub fn anexo(&self, nome: &str) -> Res<(String, u64)> {
        self.anexos.get(nome).cloned().ok_or_else(|| {
            erro(format!(
                "A versão {} foi publicada sem o arquivo {nome}.",
                self.versao
            ))
        })
    }
}

fn descrever(funcao: &str) -> &'static str {
    match funcao {
        baiacu_atualizador::FILE_UPDATE => "o pacote de atualização",
        baiacu_atualizador::FILE_INSTALLER => "o instalador",
        baiacu_atualizador::FILE_SERVER => "o instalador do servidor",
        baiacu_atualizador::FILE_PORTABLE => "a versão portátil",
        "docker-amd64" | "docker-arm64" => "o pacote Docker",
        _ => "um arquivo necessário",
    }
}

/// Baixa e confere a assinatura do catálogo de uma release da API.
fn catalogo_da(r: &Value) -> Res<Catalog> {
    let versao = versao_da_tag(r);
    let nome = baiacu_atualizador::catalog_name(&versao);
    let url = anexo(r, &nome)
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| erro(format!("A versão {versao} foi publicada sem o catálogo ({nome}).")))?;
    let resposta = sessao(30.0)?.get(url, &[])?;
    if resposta.status != 200 {
        return Err(erro(format!(
            "Não foi possível baixar o catálogo da versão {versao}."
        )));
    }
    baiacu_atualizador::verify_catalog(&resposta.corpo, baiacu_atualizador::PUBLIC_KEY, &versao)
        .map_err(|e| erro(format!("O catálogo da versão {versao} foi recusado: {e}")))
}

/// A versão mais nova que `atual` com um arquivo de uma das `funcoes` (o pacote do Baiacu ou o
/// instalador do servidor). Só baixa os catálogos das versões mais novas que `atual`, da mais
/// nova para trás: uma versão só do servidor não esconde a última do Baiacu, e vice-versa.
fn mais_nova_com(lista: &Value, funcoes: &[&str], atual: &str) -> Res<Option<Release>> {
    for r in candidatas(lista)
        .into_iter()
        .filter(|r| mais_nova(&versao_da_tag(r), atual))
        .take(MAX_CATALOGOS)
    {
        let release = release_de(r, catalogo_da(r)?);
        if funcoes.iter().any(|f| release.catalogo.file(f).is_some()) {
            return Ok(Some(release));
        }
    }
    Ok(None)
}

/// A versão do Baiacu mais nova que esta, para baixar. Consulta condicional, com o estado.
fn ultima_release() -> Res<Release> {
    let _consulta = CONSULTA.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let antes = ler();
    let mut e = antes.clone();
    let lista = lista_releases(Some(&mut e));
    if antes.etag != e.etag || antes.cache != e.cache {
        let _ = guardar_consulta(&antes, &e, None);
    }
    let lista = lista?.ok_or_else(|| erro(SEM_PUBLICACAO))?;
    mais_nova_com(&lista, &baiacu_atualizador::PACKAGE_ROLES, VERSAO)?
        .ok_or_else(|| erro(format!("Você já está na versão mais recente ({VERSAO}).")))
}

/// A release desta versão (para concluir a atualização feita pelo botão).
fn release_desta_versao() -> Res<Release> {
    let r = api(&format!("releases/tags/v{VERSAO}"), "")?;
    if r.status != 200 {
        return Err(erro(format!(
            "A versão {VERSAO} não está publicada para download."
        )));
    }
    let v = r.json().ok_or_else(|| erro("Resposta do GitHub ilegível."))?;
    Ok(release_de(&v, catalogo_da(&v)?))
}

// --------------------------------------------------------------------------------------------- //
// O instalador desta instalação
// --------------------------------------------------------------------------------------------- //
/// Uma instalação cujo último instalador é `instalador` (`None`: nenhum registrado, como numa
/// instalação de antes da 1.0.0.8) precisa do instalador para chegar a uma versão que pede
/// `minimo`?
pub fn falta_instalador(minimo: &str, instalador: Option<&str>) -> bool {
    instalador.is_none_or(|i| mais_nova(minimo, i))
}

/// A versão do último instalador que rodou nesta instalação (HKLM, só administradores gravam).
fn instalador_registrado() -> Option<String> {
    #[cfg(windows)]
    {
        baiacu_atualizador::pasta::versao_do_instalador(baiacu_atualizador::pasta::Produto::Baiacu)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Esta instalação só recebe a versão do catálogo pelo instalador?
pub fn exige_instalador(c: &Catalog) -> bool {
    caminhos::instalado_compartilhado()
        && falta_instalador(&c.installer_min, instalador_registrado().as_deref())
}

/// A instalação compartilhada precisa rodar o instalador desta versão uma vez: foi atualizada
/// pelo botão a partir de uma versão anterior (o atualizador, as permissões das pastas e o
/// serviço de dados são os do instalador antigo) ou está sem o serviço de dados.
pub fn instalacao_incompleta() -> bool {
    caminhos::instalado_compartilhado()
        && (modo_antigo()
            || falta_instalador(INSTALADOR_MINIMO, instalador_registrado().as_deref()))
}

// --------------------------------------------------------------------------------------------- //
// Baiacu NFS-e Server
// --------------------------------------------------------------------------------------------- //
/// O instalador do servidor publicado numa release.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseServidor {
    pub versao: String,
    pub pagina: String,
    pub setup: Arquivo,
}

/// A versão do servidor mais nova que `atual` publicada no GitHub, ou `None`.
pub fn ultima_do_servidor(atual: &str) -> Res<Option<ReleaseServidor>> {
    ultima_com(baiacu_atualizador::FILE_SERVER, atual)
}

/// A versão mais nova que `atual` com o arquivo `funcao` do catálogo (o instalador do servidor
/// no Windows; `docker-amd64` ou `docker-arm64` no Docker), ou `None`. Em `setup` vai esse arquivo.
pub fn ultima_com(funcao: &str, atual: &str) -> Res<Option<ReleaseServidor>> {
    let Some(lista) = lista_releases(None)? else {
        return Ok(None);
    };
    mais_nova_com(&lista, &[funcao], atual)?
        .map(|r| {
            Ok(ReleaseServidor {
                setup: r.arquivo(funcao)?,
                versao: r.versao,
                pagina: r.pagina,
            })
        })
        .transpose()
}

/// Baixa o instalador do servidor para `pasta` e confere a impressão digital do catálogo.
/// Devolve o caminho e a trava do arquivo (enquanto ela existir, ninguém troca o instalador).
pub fn baixar_servidor(
    r: &ReleaseServidor,
    pasta: &Path,
    avisar: Avisar,
) -> Res<(PathBuf, fs::File)> {
    let _ = fs::remove_dir_all(pasta);
    fs::create_dir_all(pasta)?;
    let destino = pasta.join(&r.setup.nome);
    let trava = baixar_conferido(&r.setup, &r.versao, &destino, 97, avisar)?;
    avisar(&json!({"percentual": 100, "etapa": "Pronto para instalar"}));
    Ok((destino, trava))
}

// --------------------------------------------------------------------------------------------- //
// Verificar
// --------------------------------------------------------------------------------------------- //
/// Procura versão nova. `automatica`: chamada sozinha (logo depois do login, com `ao_entrar`,
/// ou de tempos em tempos com o programa aberto) — respeita a frequência escolhida, o
/// "procurar sozinho" desligado e a versão pulada (devolve `{"disponivel": false}` sem ir à
/// internet quando não é hora). `exige_instalador`: esta instalação só recebe a versão pelo
/// instalador, com permissão de administrador.
pub fn verificar(automatica: bool, ao_entrar: bool) -> Res<Value> {
    let _consulta = CONSULTA.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut e = ler();
    let agora = chrono::Utc::now();
    if automatica && (!e.automatica || !hora_de_procurar(&e, agora, ao_entrar)) {
        return Ok(json!({ "disponivel": false, "versao_atual": VERSAO, "consultou": false }));
    }
    let antes = e.clone();
    let lista = lista_releases(Some(&mut e));
    // A contagem recomeça a cada procura, deu certo ou não: um GitHub fora do ar não vira
    // uma consulta a cada abertura do programa.
    let e = guardar_consulta(&antes, &e, Some(agora.to_rfc3339())).unwrap_or_else(|_| ler());
    let sem_publicacao = json!({
        "disponivel": false,
        "consultou": true,
        "versao_atual": VERSAO,
        "aviso": SEM_PUBLICACAO,
    });
    let Some(lista) = lista? else {
        return Ok(sem_publicacao);
    };
    if candidatas(&lista).is_empty() {
        return Ok(sem_publicacao);
    }
    let Some(r) = mais_nova_com(&lista, &baiacu_atualizador::PACKAGE_ROLES, VERSAO)? else {
        return Ok(json!({ "disponivel": false, "consultou": true, "versao_atual": VERSAO }));
    };
    let suprimida = automatica && (!e.automatica || e.pular == r.versao);
    let exige = exige_instalador(&r.catalogo);
    let baixa = if exige {
        r.catalogo.file(baiacu_atualizador::FILE_INSTALLER)
    } else {
        r.catalogo.package()
    };
    Ok(json!({
        "disponivel": !suprimida,
        "consultou": true,
        "versao_atual": VERSAO,
        "versao": r.versao,
        "pagina": r.pagina,
        "tamanho": baixa.map_or(0, |f| f.size),
        "instalavel": instalado().is_some(),
        "exige_instalador": exige,
    }))
}

// --------------------------------------------------------------------------------------------- //
// Baixar e preparar
// --------------------------------------------------------------------------------------------- //
/// A pasta do programa instalado (a do .exe), se este processo é o programa empacotado.
pub fn instalado() -> Option<PathBuf> {
    let programa = caminhos::programa();
    if caminhos::instalado_compartilhado() && programa.join(NOME_EXE).is_file() {
        return Some(programa);
    }
    let exe = std::env::current_exe().ok()?;
    let pasta = exe.parent()?.to_path_buf();
    let nome = exe.file_name()?.to_string_lossy().to_string();
    (nome.eq_ignore_ascii_case(NOME_EXE)
        && caminhos::normalizar(&pasta) == caminhos::normalizar(&caminhos::programa()))
    .then_some(pasta)
}

fn pasta_trabalho() -> PathBuf {
    // Isola instalações portáteis diferentes, sem gravar no diretório do programa.
    let id = hex::encode(Sha256::digest(
        caminhos::programa().to_string_lossy().as_bytes(),
    ));
    std::env::temp_dir()
        .join("BaiacuNFSe")
        .join(&id[..24])
        .join(PASTA)
}

/// Abre o arquivo para leitura, sem deixar ninguém gravar nele nem apagá-lo enquanto aberto.
fn abrir_travado(caminho: &Path) -> std::io::Result<fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const SO_LEITURA: u32 = 0x0000_0001; // FILE_SHARE_READ
        fs::OpenOptions::new()
            .read(true)
            .share_mode(SO_LEITURA)
            .open(caminho)
    }
    #[cfg(not(windows))]
    {
        fs::File::open(caminho)
    }
}

/// SHA-256 (hex minúsculo) do que resta para ler.
fn sha256_de(leitor: &mut impl Read) -> Res<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = leitor.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// Baixa um arquivo da versão para `destino`, com o andamento de 0 a `ate` por cento, e confere
/// a impressão digital do catálogo com o arquivo já travado. Devolve a trava: enquanto ela
/// existir, o arquivo conferido não muda.
fn baixar_conferido(
    a: &Arquivo,
    versao: &str,
    destino: &Path,
    ate: u64,
    avisar: Avisar,
) -> Res<fs::File> {
    let etapa = format!("Baixando a versão {versao}");
    let total = a.tamanho;
    avisar(&json!({
        "percentual": if total > 0 { json!(0) } else { Value::Null },
        "etapa": etapa,
    }));
    let mut ultimo = -1i64;
    sessao(120.0)?.baixar(&a.url, destino, &mut |lidos| {
        if total > 0 {
            let p = (lidos.min(total).saturating_mul(ate) / total) as i64;
            if p != ultimo {
                ultimo = p;
                avisar(&json!({
                    "percentual": p,
                    "etapa": format!("{etapa} ({} de {} MB)", lidos / 1_048_576, total / 1_048_576),
                }));
            }
        }
    })?;
    avisar(&json!({"percentual": ate, "etapa": "Conferindo o arquivo baixado"}));
    let mut trava = abrir_travado(destino)?;
    if sha256_de(&mut trava)? != a.sha256 {
        drop(trava);
        let _ = fs::remove_file(destino);
        return Err(erro(
            "O arquivo baixado não confere com a impressão digital publicada (pode ter vindo corrompido). Nada foi alterado; tente de novo.",
        ));
    }
    Ok(trava)
}

/// Caminho simples: baixa e prepara a última versão (sem instalar). Na instalação
/// compartilhada, quem baixa e confere é o serviço atualizador; na portátil, este processo.
/// Devolve a versão preparada.
pub fn baixar(versao_exibida: Option<&str>, avisar: Avisar) -> Res<Value> {
    #[cfg(windows)]
    {
        let helper = caminhos::programa().join("service/baiacu-atualizador.exe");
        baiacu_atualizador::client::check_startup_support(&helper)
            .map_err(|e| erro(e.to_string()))?;
        if caminhos::instalado_compartilhado() {
            baiacu_atualizador::client::ensure(&helper).map_err(|e| erro(e.to_string()))?;
        }
    }
    let r = ultima_release()?;
    if versao_exibida.is_some_and(|versao| versao != r.versao) {
        return Err(erro(
            "A última versão mudou. Procure por atualizações novamente.",
        ));
    }
    #[cfg(windows)]
    if caminhos::instalado_compartilhado() {
        if exige_instalador(&r.catalogo) {
            return Err(erro(format!(
                "A versão {} é instalada pelo instalador, com permissão de administrador.",
                r.versao
            )));
        }
        baiacu_atualizador::client::prepare(
            &caminhos::programa(),
            &r.versao,
            std::process::id(),
            |v| avisar(v),
        )
        .map_err(|e| erro(e.to_string()))?;
        return Ok(json!({"versao": r.versao, "protegido": true}));
    }
    let pacote = r.pacote()?;
    let pasta = pasta_trabalho();
    let _ = fs::remove_dir_all(&pasta);
    fs::create_dir_all(&pasta)?;
    // O pacote tem o manifesto assinado ao lado: o atualizador confere de novo antes de trocar.
    let (url_assinatura, _) = r.anexo(&format!("{}.sig.json", pacote.nome))?;
    let assinatura = sessao(30.0)?.get(&url_assinatura, &[])?;
    if assinatura.status != 200 {
        return Err(erro("Não foi possível baixar a assinatura."));
    }
    let manifesto =
        baiacu_atualizador::verify(&assinatura.corpo, baiacu_atualizador::PUBLIC_KEY, &r.versao)
            .map_err(|e| erro(format!("Assinatura inválida: {e}")))?;
    // O manifesto leva sempre o rótulo `-windows.zip` (conferido em `verify`), mesmo quando o
    // pacote publicado é o `-x64-portable.zip`: o que liga os dois é a impressão digital.
    if manifesto.sha256.to_ascii_lowercase() != pacote.sha256 {
        return Err(erro("O pacote assinado não confere com o catálogo da versão."));
    }
    fs::write(pasta.join("release.sig.json"), &assinatura.corpo)?;
    let zip = pasta.join("release.zip");
    drop(baixar_conferido(&pacote, &r.versao, &zip, 90, avisar)?);
    avisar(&json!({"percentual": 95, "etapa": "Preparando a instalação"}));
    let programa = baiacu_atualizador::extract(&zip, &pasta.join("novo"), &manifesto)
        .map_err(|e| erro(e.to_string()))?;
    fs::write(pasta.join("versao.txt"), &r.versao)?;
    avisar(&json!({"percentual": 100, "etapa": "Pronto para instalar"}));
    Ok(json!({ "versao": r.versao, "pasta": programa.to_string_lossy() }))
}

// --------------------------------------------------------------------------------------------- //
// Pelo instalador (com permissão de administrador)
// --------------------------------------------------------------------------------------------- //
/// Caminho completo: baixa o instalador da versão, confere a impressão digital do catálogo e o
/// abre com permissão de administrador (o Windows pergunta). `versao` igual à deste programa
/// conclui a atualização feita pelo botão; mais nova, instala a versão nova. Roda no processo
/// da tela, para o pedido de permissão aparecer na área de trabalho de quem clicou. Com o
/// instalador aberto, o programa fecha para ele trocar os arquivos.
pub fn pelo_instalador(versao: Option<&str>, avisar: Avisar) -> Res<Value> {
    let versao = versao.ok_or_else(|| erro("Confirme a versão que deseja instalar."))?;
    if !caminhos::instalado_compartilhado() || instalado().is_none() {
        return Err(erro("Só a versão instalada usa o instalador."));
    }
    let release = if versao == VERSAO {
        release_desta_versao()?
    } else {
        let lista = lista_releases(None)?.ok_or_else(|| erro(SEM_PUBLICACAO))?;
        let r = mais_nova_com(&lista, &baiacu_atualizador::PACKAGE_ROLES, VERSAO)?
            .ok_or_else(|| erro(format!("Você já está na versão mais recente ({VERSAO}).")))?;
        if r.versao != versao {
            return Err(erro(
                "A última versão mudou. Procure por atualizações novamente.",
            ));
        }
        r
    };
    let instalador = release.arquivo(baiacu_atualizador::FILE_INSTALLER)?;
    let pasta = std::env::temp_dir().join("BaiacuNFSe").join("instalador");
    let _ = fs::remove_dir_all(&pasta);
    fs::create_dir_all(&pasta)?;
    let destino = pasta.join(&instalador.nome);
    let trava = baixar_conferido(&instalador, &release.versao, &destino, 95, avisar)?;
    avisar(&json!({"percentual": 100, "etapa": "Aguardando a permissão de administrador"}));
    executar_como_administrador(&destino)?;
    // A trava fica até o programa fechar: ninguém troca o instalador enquanto ele começa.
    std::mem::forget(trava);
    crate::registro::info(
        "atualizacao",
        &format!("instalador aberto versao={} atual={VERSAO}", release.versao),
    );
    Ok(json!({"versao": release.versao}))
}

/// Abre o programa pedindo permissão de administrador (UAC), sem esperar ele terminar.
#[cfg(windows)]
fn executar_como_administrador(programa: &Path) -> Res<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_SHOWNORMAL};
    const CANCELADO: i32 = 1223; // ERROR_CANCELLED: a pessoa não deu a permissão
    let largo = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let verbo = largo("runas".as_ref());
    let arquivo = largo(programa.as_os_str());
    let pasta = largo(programa.parent().unwrap_or(programa).as_os_str());
    // SAFETY: estrutura C só com inteiros e ponteiros; zerada é o estado inicial documentado.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    // A janela em primeiro plano é a do Baiacu (quem clicou): o pedido de permissão vem na frente.
    info.hwnd = unsafe { GetForegroundWindow() };
    info.lpVerb = verbo.as_ptr();
    info.lpFile = arquivo.as_ptr();
    info.lpDirectory = pasta.as_ptr();
    info.nShow = SW_SHOWNORMAL as i32;
    // SAFETY: os textos vivem até o fim da função; o COM é desfeito só se esta chamada o iniciou.
    let com = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    let ok = unsafe { ShellExecuteExW(&mut info) } != 0;
    let falha = std::io::Error::last_os_error();
    if com >= 0 {
        unsafe { CoUninitialize() };
    }
    if ok {
        return Ok(());
    }
    Err(erro(if falha.raw_os_error() == Some(CANCELADO) {
        "A permissão de administrador não foi dada. Nada foi alterado.".to_string()
    } else {
        format!("Não foi possível abrir o instalador: {falha}")
    }))
}

#[cfg(not(windows))]
fn executar_como_administrador(_programa: &Path) -> Res<()> {
    Err(erro("O instalador existe só no Windows."))
}

// --------------------------------------------------------------------------------------------- //
// Instalar
// --------------------------------------------------------------------------------------------- //
/// A instalação compartilhada usa SCM; a portátil usa o mesmo verificador sem privilégios.
pub fn instalar(versao_confirmada: Option<&str>) -> Res<Value> {
    let programa =
        instalado().ok_or_else(|| erro("Atualização disponível apenas no pacote Windows."))?;
    #[cfg(windows)]
    if caminhos::instalado_compartilhado() {
        use std::os::windows::process::CommandExt;
        let version = versao_confirmada.ok_or_else(|| erro("Confirme a versão preparada."))?;
        if !mais_nova(version, VERSAO) { return Err(erro("Versão antiga recusada.")); }
        let helper = programa.join("service/baiacu-atualizador.exe");
        baiacu_atualizador::client::check_startup_support(&helper).map_err(|e| erro(e.to_string()))?;
        baiacu_atualizador::client::ensure(&helper).map_err(|e| erro(e.to_string()))?;
        baiacu_atualizador::client::start(version, std::process::id(), "install").map_err(|e| erro(e.to_string()))?;
        std::process::Command::new(helper).arg("--watch").current_dir(&programa).creation_flags(0x08000000 | 0x00000008).spawn()?;
        return Ok(json!({"versao":version}));
    }
    let trabalho = pasta_trabalho();
    let versao = fs::read_to_string(trabalho.join("versao.txt"))?;
    if versao_confirmada.is_some_and(|confirmada| confirmada != versao.trim()) {
        return Err(erro(
            "O pacote preparado mudou. Baixe novamente a versão que deseja instalar.",
        ));
    }
    let _manifesto = baiacu_atualizador::verify(
        &fs::read(trabalho.join("release.sig.json"))?,
        baiacu_atualizador::PUBLIC_KEY,
        versao.trim(),
    )
    .map_err(|e| erro(e.to_string()))?;
    #[cfg(windows)]
    {
        use std::io::{BufRead, BufReader};
        use std::os::windows::process::CommandExt;
        use std::process::Stdio;
        let helper = programa.join("service/baiacu-atualizador.exe");
        baiacu_atualizador::client::check_startup_support(&helper)
            .map_err(|e| erro(e.to_string()))?;
        let mut cmd = std::process::Command::new(&helper);
        cmd.creation_flags(0x08000000 | 0x00000008);
        if caminhos::instalado_compartilhado() {
            baiacu_atualizador::client::ensure(&helper).map_err(|e| erro(e.to_string()))?;
            baiacu_atualizador::client::start(versao.trim(), std::process::id(), "install")
                .map_err(|e| erro(e.to_string()))?;
            cmd.arg("--watch").current_dir(&programa).spawn()?;
        } else {
            // Falha antes de fechar se o ZIP foi extraído numa pasta sem permissão de escrita.
            let probe = programa.join(format!(".update-probe-{}", std::process::id()));
            fs::File::create(&probe).map_err(|_| erro("A pasta portátil não permite atualização. Mova o Baiacu para uma pasta sua ou use o instalador."))?;
            fs::remove_file(probe)?;
            let mut filho = cmd
                .arg("--portable-ack")
                .arg(versao.trim())
                .arg(std::process::id().to_string())
                .arg(&trabalho)
                .stdout(Stdio::piped())
                .spawn()?;
            let stdout = filho
                .stdout
                .take()
                .ok_or_else(|| erro("Atualizador sem canal de confirmação."))?;
            let mut resposta = String::new();
            BufReader::new(stdout).read_line(&mut resposta)?;
            let resposta = resposta.trim();
            if resposta != "READY" {
                let _ = filho.wait();
                return Err(erro(if resposta.is_empty() {
                    "O atualizador fechou antes de preparar a instalação."
                } else {
                    resposta
                }));
            }
        }
        Ok(json!({"versao": versao.trim()}))
    }
    #[cfg(not(windows))]
    {
        let _ = (programa, _manifesto);
        Err(erro("Atualização disponível somente no Windows."))
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn intervalo_da_procura_automatica() {
        let agora = chrono::Utc::now();
        let mut e = Estado::default();
        assert_eq!(e.intervalo(), 24); // sem escolha: uma vez por dia
        assert!(e.automatica);
        assert!(hora_de_procurar(&e, agora, true)); // nunca procurou
        e.ultima = (agora - chrono::Duration::minutes(90)).to_rfc3339();
        assert!(!hora_de_procurar(&e, agora, true));
        e.intervalo_horas = 1;
        assert!(hora_de_procurar(&e, agora, false));
        e.intervalo_horas = 6;
        assert!(!hora_de_procurar(&e, agora, true));
        e.intervalo_horas = 7; // fora das opções: volta ao padrão
        assert_eq!(e.intervalo(), 24);
        // "Ao abrir o programa": a cada login, mesmo que tenha procurado há pouco; nunca com
        // o programa aberto.
        e.intervalo_horas = AO_ABRIR;
        e.ultima = agora.to_rfc3339();
        assert!(hora_de_procurar(&e, agora, true));
        assert!(!hora_de_procurar(&e, agora, false));
        // Estado gravado pela 1.0.0.4 (sem os campos novos) continua uma vez por dia.
        let antigo: Estado =
            serde_json::from_str(r#"{"automatica":true,"ultima":"","pular":""}"#).unwrap();
        assert_eq!(antigo.intervalo(), 24);
        assert!(antigo.etag.is_empty());
    }

    #[test]
    fn compara_versoes() {
        assert!(mais_nova("v0.9.1", "0.9.0"));
        assert!(mais_nova("1.0.0", "0.9.9"));
        assert!(mais_nova("0.10.0", "0.9.0"));
        assert!(!mais_nova("v0.9.0", "0.9.0"));
        assert!(!mais_nova("0.8.5", "0.9.0"));
        assert_eq!(partes("v1.2"), vec![1, 2]);
    }

    fn catalogo(versao: &str, arquivos: &[(&str, &str)]) -> Catalog {
        Catalog {
            product: baiacu_atualizador::PRODUCT_CATALOG.into(),
            version: versao.into(),
            files: arquivos
                .iter()
                .map(|(funcao, nome)| {
                    (
                        funcao.to_string(),
                        baiacu_atualizador::CatalogFile {
                            name: nome.to_string(),
                            sha256: "AB".repeat(32),
                            size: 7,
                        },
                    )
                })
                .collect(),
            installer_min: "1.0.0.8".into(),
        }
    }

    fn anexo(nome: &str) -> Value {
        json!({"name": nome, "browser_download_url": format!("https://x/{nome}"), "size": 10})
    }

    #[test]
    fn candidatas_sao_as_releases_com_catalogo_da_mais_nova_para_tras() {
        let lista = json!([
            {"tag_name": "v1.0.0.9", "draft": false, "prerelease": false,
             "assets": [anexo("Baiacu-NFS-e-1.0.0.9-release.json")]},
            {"tag_name": "v1.0.0.11", "draft": true, "prerelease": false,
             "assets": [anexo("Baiacu-NFS-e-1.0.0.11-release.json")]},
            {"tag_name": "v1.0.0.12", "draft": false, "prerelease": true,
             "assets": [anexo("Baiacu-NFS-e-1.0.0.12-release.json")]},
            // Sem catálogo (as versões até a 1.0.0.7): não é candidata.
            {"tag_name": "v1.0.0.13", "draft": false, "prerelease": false,
             "assets": [anexo("Baiacu-NFS-e-1.0.0.13-windows.zip")]},
            // O catálogo tem de ser o da própria versão.
            {"tag_name": "v1.0.0.14", "draft": false, "prerelease": false,
             "assets": [anexo("Baiacu-NFS-e-1.0.0.9-release.json")]},
            {"tag_name": "v1.0.0.10", "draft": false, "prerelease": false,
             "assets": [anexo("Baiacu-NFS-e-1.0.0.10-release.json")]},
            {"tag_name": "v1.0.0.8", "draft": false, "prerelease": false,
             "assets": [anexo("Baiacu-NFS-e-1.0.0.8-release.json")]},
        ]);
        let versoes: Vec<String> = candidatas(&lista).into_iter().map(versao_da_tag).collect();
        assert_eq!(versoes, ["1.0.0.10", "1.0.0.9", "1.0.0.8"]);
        assert!(candidatas(&json!([])).is_empty());
        assert!(candidatas(&json!({"message": "Not Found"})).is_empty());
    }

    #[test]
    fn arquivos_vem_do_catalogo_e_dos_anexos() {
        let v = json!({
            "tag_name": "v1.0.0.9",
            "html_url": "https://github.com/x/y/releases/tag/v1.0.0.9",
            "assets": [
                anexo("Baiacu-NFS-e-1.0.0.9-windows.zip"),
                anexo("Baiacu-NFS-e-1.0.0.9-windows.zip.sig.json"),
                anexo("Baiacu-NFS-e-1.0.0.9-release.json"),
            ]
        });
        let r = release_de(
            &v,
            catalogo(
                "1.0.0.9",
                &[
                    ("atualizacao", "Baiacu-NFS-e-1.0.0.9-windows.zip"),
                    ("instalador", "Baiacu-NFS-e-1.0.0.9-windows-x64-setup.exe"),
                ],
            ),
        );
        assert_eq!(r.versao, "1.0.0.9");
        assert!(r.pagina.ends_with("/v1.0.0.9"));
        let pacote = r.arquivo(baiacu_atualizador::FILE_UPDATE).unwrap();
        assert_eq!(pacote.url, "https://x/Baiacu-NFS-e-1.0.0.9-windows.zip");
        assert_eq!(pacote.sha256, "ab".repeat(32)); // comparado em minúsculas
        assert_eq!(pacote.tamanho, 7); // o tamanho do catálogo vale
        assert!(r.anexo("Baiacu-NFS-e-1.0.0.9-windows.zip.sig.json").is_ok());
        // No catálogo, mas não anexado à release.
        let erro = r.arquivo(baiacu_atualizador::FILE_INSTALLER).unwrap_err();
        assert!(erro.msg.contains("Baiacu-NFS-e-1.0.0.9-windows-x64-setup.exe"));
        // Fora do catálogo.
        let erro = r.arquivo(baiacu_atualizador::FILE_SERVER).unwrap_err();
        assert!(erro.msg.contains("instalador do servidor"));
    }

    #[test]
    fn pacote_do_botao_prefere_o_portatil_e_aceita_o_antigo() {
        let v = |versao: &str, nomes: &[&str]| {
            json!({"tag_name": format!("v{versao}"), "assets": nomes.iter().map(|n| anexo(n)).collect::<Vec<_>>()})
        };
        // Depois da ponte: só o portátil.
        let r = release_de(
            &v("1.1.1", &["Baiacu-NFS-e-1.1.1-x64-portable.zip"]),
            catalogo("1.1.1", &[("portatil", "Baiacu-NFS-e-1.1.1-x64-portable.zip")]),
        );
        assert_eq!(r.pacote().unwrap().nome, "Baiacu-NFS-e-1.1.1-x64-portable.zip");
        // A ponte (1.1.0): os dois; o portátil vence.
        let r = release_de(
            &v("1.1.0", &["Baiacu-NFS-e-1.1.0-windows.zip", "Baiacu-NFS-e-1.1.0-x64-portable.zip"]),
            catalogo(
                "1.1.0",
                &[
                    ("atualizacao", "Baiacu-NFS-e-1.1.0-windows.zip"),
                    ("portatil", "Baiacu-NFS-e-1.1.0-x64-portable.zip"),
                ],
            ),
        );
        assert_eq!(r.pacote().unwrap().nome, "Baiacu-NFS-e-1.1.0-x64-portable.zip");
        // Só o antigo.
        let r = release_de(
            &v("1.0.0.9", &["Baiacu-NFS-e-1.0.0.9-windows.zip"]),
            catalogo("1.0.0.9", &[("atualizacao", "Baiacu-NFS-e-1.0.0.9-windows.zip")]),
        );
        assert_eq!(r.pacote().unwrap().nome, "Baiacu-NFS-e-1.0.0.9-windows.zip");
        // Release só do servidor: sem pacote.
        let r = release_de(
            &v("1.1.2", &["Baiacu-NFS-e-Server-1.1.2-windows-x64-setup.exe"]),
            catalogo("1.1.2", &[("servidor", "Baiacu-NFS-e-Server-1.1.2-windows-x64-setup.exe")]),
        );
        assert!(r.pacote().unwrap_err().msg.contains("pacote de atualização"));
        assert!(r.catalogo.package().is_none());
    }

    #[test]
    fn instalador_minimo() {
        // Sem registro: nenhum instalador desde a 1.0.0.8 (atualizada pelo botão da 1.0.0.7).
        assert!(falta_instalador("1.0.0.8", None));
        assert!(!falta_instalador("1.0.0.8", Some("1.0.0.8")));
        assert!(!falta_instalador("1.0.0.8", Some("1.0.0.10")));
        assert!(falta_instalador("1.0.0.10", Some("1.0.0.9")));
        assert!(!mais_nova(INSTALADOR_MINIMO, VERSAO), "o mínimo não passa da própria versão");
    }

    #[test]
    fn arquivo_conferido_fica_travado() {
        let base = std::env::temp_dir().join(format!("baiacu_trava_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let caminho = base.join("instalador.exe");
        fs::write(&caminho, b"conteudo").unwrap();
        let mut trava = abrir_travado(&caminho).unwrap();
        assert_eq!(
            sha256_de(&mut trava).unwrap(),
            hex::encode(Sha256::digest(b"conteudo"))
        );
        // Ler continua possível (o instalador lê a si mesmo); gravar e apagar, não.
        assert_eq!(fs::read(&caminho).unwrap(), b"conteudo");
        #[cfg(windows)]
        {
            assert!(fs::OpenOptions::new().write(true).open(&caminho).is_err());
            assert!(fs::remove_file(&caminho).is_err());
        }
        drop(trava);
        fs::remove_file(&caminho).unwrap();
        let _ = fs::remove_dir_all(&base);
    }
}
