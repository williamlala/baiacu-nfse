//! Preferências desta instalação: aparência, leitor de PDF, bandeja, animação do login, procura
//! de atualizações e, no modo cliente, o ambiente de cada prestador.
//!
//! Valem para a instalação, nos dois modos, e ficam no arquivo `preferencias.json` da pasta
//! `database`: ao lado do programa na versão portátil e em `ProgramData\Baiacu NFS-e\database`
//! na instalada (onde quem grava é o serviço de dados). No modo cliente, nada disso vai para o
//! servidor, que é de todos os computadores.
//!
//! Até a 1.0.0.7, o modo normal guardava essas preferências dentro do banco. Na primeira vez que
//! o banco é aberto, elas são copiadas para o arquivo (uma vez só); depois, vale o arquivo.
use std::{cell::Cell, collections::BTreeMap, fs, io::Write, path::PathBuf, sync::Mutex};

use crate::erro::{Erro, Res};

thread_local! {
    static NO_CLIENTE: Cell<bool> = const { Cell::new(false) };
}

/// Roda `executar` como uma chamada do modo cliente (sem banco local aberto).
pub(crate) fn no_cliente<T>(executar: impl FnOnce() -> T) -> T {
    struct Restaurar(bool);
    impl Drop for Restaurar {
        fn drop(&mut self) {
            NO_CLIENTE.with(|ativo| ativo.set(self.0));
        }
    }
    let _restaurar = Restaurar(NO_CLIENTE.with(|ativo| ativo.replace(true)));
    executar()
}

/// A chamada em curso é do modo cliente.
pub(crate) fn ativas() -> bool {
    NO_CLIENTE.with(Cell::get)
}

/// Preferências que a tela grava diretamente. As outras (aparência, atualizações) passam pelos
/// próprios módulos, que conferem o valor. No modo cliente, também o ambiente de cada prestador
/// (`ambiente.<CPF ou CNPJ>`).
const DA_TELA: [&str; 4] = ["ui.pdf_nativo", "ui.minimizar_ao_fechar", "ui.animacao_login", "ui.noticias"];

/// Preferências de cada usuário, guardadas neste computador: a animação do login, a tarja do
/// ambiente em produção e até onde ele já viu as Notícias da NFS-e.
const POR_USUARIO: [&str; 3] = ["ui.animacao_login.", "ui.tarja_producao.", "ui.noticias_vistas."];

fn ambiente_de_prestador(chave: &str) -> bool {
    chave.strip_prefix("ambiente.").is_some_and(|doc| {
        matches!(doc.len(), 11 | 14) && doc.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Uma preferência de um usuário ([POR_USUARIO]), como `ui.animacao_login.u<id>` no modo
/// normal e `ui.animacao_login.<base>.u<id>` no cliente (`<base>`: 12 dígitos hexadecimais que
/// a tela tira da identidade do servidor, para os usuários de servidores diferentes não se
/// misturarem). Devolve o id do usuário.
pub(crate) fn usuario_da_preferencia(chave: &str) -> Option<i64> {
    let resto = POR_USUARIO.iter().find_map(|prefixo| chave.strip_prefix(prefixo))?;
    let id = match resto.split_once('.') {
        Some((base, id))
            if base.len() == 12 && base.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) =>
        {
            id
        }
        Some(_) => return None,
        None => resto,
    };
    let digitos = id.strip_prefix('u')?;
    if digitos.is_empty() || digitos.len() > 18 || !digitos.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digitos.parse().ok()
}

fn da_tela(chave: &str) -> bool {
    DA_TELA.contains(&chave)
        || usuario_da_preferencia(chave).is_some()
        || (ativas() && ambiente_de_prestador(chave))
}

/// Permissão que grava cada preferência da tela no modo normal (no cliente, quem decide é o
/// servidor, antes de a tela mostrar o controle).
pub(crate) fn permissao_para_gravar(chave: &str) -> Option<&'static str> {
    match chave {
        "ui.pdf_nativo" => Some("config.pdf"),
        "ui.animacao_login" => Some("config.personalizacao"),
        "ui.minimizar_ao_fechar" | "ui.noticias" => Some("config.geral"),
        _ => None,
    }
}

/// Métodos que leem ou gravam estas preferências no modo cliente. Na instalação com serviço de
/// dados, eles vão para o serviço, que é quem grava na pasta `database`.
pub(crate) fn metodo_de_preferencia(metodo: &str) -> bool {
    matches!(
        metodo,
        "preferencias.ler"
            | "preferencias.gravar"
            | "aparencia.carregar"
            | "aparencia.salvar"
            | "atualizacao.estado"
            | "atualizacao.configurar"
            | "atualizacao.verificar"
    )
}

/// Um arquivo maior que isto não foi o programa que gravou: é ignorado. A procura de
/// atualizações guarda ali a última resposta do GitHub (perto de 100 KB hoje).
const LIMITE: u64 = 8 * 1024 * 1024;

static ARQUIVO: Mutex<()> = Mutex::new(());

const NOME: &str = "preferencias.json";

/// Marca, dentro do arquivo, que as preferências antigas do banco já foram copiadas.
const MIGRADO: &str = "_copiado_do_banco";

fn arquivo() -> Res<PathBuf> {
    // Em desenvolvimento, cada "computador" simulado tem a própria pasta (como o perfil de acesso).
    #[cfg(debug_assertions)]
    if let Some(pasta) = std::env::var_os("NFSE_PERFIS_CLIENTE").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(pasta).join(NOME));
    }
    Ok(crate::caminhos::raiz().join("database").join(NOME))
}

fn ler_todas() -> BTreeMap<String, String> {
    let Ok(caminho) = arquivo() else {
        return BTreeMap::new();
    };
    if !fs::metadata(&caminho).is_ok_and(|m| m.is_file() && m.len() <= LIMITE) {
        return BTreeMap::new();
    }
    fs::read(&caminho)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Grava num arquivo ao lado e troca de nome: uma queda no meio deixa o arquivo anterior inteiro.
fn gravar_todas(todas: &BTreeMap<String, String>) -> Res<()> {
    let caminho = arquivo()?;
    let pasta = caminho
        .parent()
        .ok_or_else(|| Erro::runtime("Pasta de preferências inválida."))?;
    fs::create_dir_all(pasta)?;
    let provisorio = pasta.join(format!("{NOME}.{}.tmp", std::process::id()));
    let resultado = (|| -> Res<()> {
        let mut saida = fs::File::create(&provisorio)?;
        saida.write_all(&serde_json::to_vec_pretty(todas)?)?;
        saida.sync_all()?;
        drop(saida);
        fs::rename(&provisorio, &caminho)?;
        Ok(())
    })();
    if resultado.is_err() {
        let _ = fs::remove_file(&provisorio);
    }
    resultado
}

/// Trava as preferências neste processo e, quando dá, entre processos (a versão portátil pode
/// ter o modo normal e o modo cliente abertos na mesma pasta): ler, mudar e gravar não se cruzam.
struct Trava {
    _processo: std::sync::MutexGuard<'static, ()>,
    _arquivo: Option<fs::File>,
}

fn trava() -> Trava {
    let processo = ARQUIVO.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let arquivo = arquivo().ok().and_then(|caminho| {
        let pasta = caminho.parent()?;
        fs::create_dir_all(pasta).ok()?;
        let trava = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(pasta.join(format!("{NOME}.lock")))
            .ok()?;
        trava.lock().ok()?;
        Some(trava)
    });
    Trava { _processo: processo, _arquivo: arquivo }
}

/// Copia, uma vez, as preferências que o modo normal guardava no banco. Sem o banco aberto
/// (antes do login), fica para a próxima leitura.
fn copiar_do_banco(todas: &mut BTreeMap<String, String>) -> bool {
    if ativas() || todas.contains_key(MIGRADO) || !crate::banco::destrancado() {
        return false;
    }
    let antigas = (|| -> Res<Vec<(String, String)>> {
        let con = crate::banco::conn()?;
        let mut consulta = con.prepare(
            "SELECT chave, valor FROM meta WHERE chave IN ('ui.aparencia', 'atualizacao', \
             'ui.animacao_login', 'ui.pdf_nativo', 'ui.minimizar_ao_fechar') \
             OR chave LIKE 'ui.pdf_nativo.%' OR chave LIKE 'ui.minimizar_ao_fechar.%'",
        )?;
        let linhas = consulta.query_map([], |linha| Ok((linha.get(0)?, linha.get(1)?)))?;
        Ok(linhas.collect::<Result<_, _>>()?)
    })();
    let Ok(antigas) = antigas else {
        return false;
    };
    for (chave, valor) in antigas {
        todas.entry(chave).or_insert(valor);
    }
    todas.insert(MIGRADO.to_owned(), "1".to_owned());
    true
}

fn com_preferencias<T>(fazer: impl FnOnce(&mut BTreeMap<String, String>) -> Res<(T, bool)>) -> Res<T> {
    let _trava = trava();
    let mut todas = ler_todas();
    let copiou = copiar_do_banco(&mut todas);
    let (valor, mudou) = fazer(&mut todas)?;
    if mudou || copiou {
        // Uma cópia que não conseguiu gravar é refeita na próxima leitura.
        let gravou = gravar_todas(&todas);
        if mudou {
            gravou?;
        }
    }
    Ok(valor)
}

/// Valor guardado nesta instalação ("" quando não há).
pub(crate) fn ler(chave: &str) -> String {
    com_preferencias(|todas| Ok((todas.get(chave).cloned().unwrap_or_default(), false)))
        .unwrap_or_default()
}

/// Valor da instalação; sem ele, o que o modo normal guardava para o prestador (até a 1.0.0.7,
/// o leitor de PDF e a bandeja eram escolhidos por prestador).
fn ler_com_prestador(chave: &str, prestador: &str) -> String {
    let doc = crate::cofre::so_doc(prestador);
    com_preferencias(|todas| {
        let valor = todas
            .get(chave)
            .or_else(|| (!doc.is_empty()).then(|| todas.get(&format!("{chave}.{doc}"))).flatten())
            .cloned()
            .unwrap_or_default();
        Ok((valor, false))
    })
    .unwrap_or_default()
}

/// Lê, muda e grava uma preferência desta instalação. Devolve o valor gravado.
pub(crate) fn alterar(chave: &str, mudar: impl FnOnce(&mut String) -> Res<()>) -> Res<String> {
    com_preferencias(|todas| {
        let mut valor = todas.get(chave).cloned().unwrap_or_default();
        mudar(&mut valor)?;
        todas.insert(chave.to_owned(), valor.clone());
        Ok((valor, true))
    })
}

/// Preferência guardada nesta instalação.
pub(crate) fn meta(chave: &str) -> Res<String> {
    Ok(ler(chave))
}

/// Grava uma preferência desta instalação.
pub(crate) fn definir_meta(chave: &str, valor: &str) -> Res<()> {
    alterar(chave, |atual| {
        valor.clone_into(atual);
        Ok(())
    })
    .map(drop)
}

fn conferir_da_tela(chave: &str) -> Res<()> {
    if !da_tela(chave) {
        return Err(Erro::valor("Esta preferência não pode ser alterada diretamente."));
    }
    Ok(())
}

/// `preferencias.ler`: uma preferência da tela, nesta instalação.
pub(crate) fn ler_da_tela(chave: &str, prestador: &str) -> Res<String> {
    conferir_da_tela(chave)?;
    Ok(ler_com_prestador(chave, prestador))
}

/// `preferencias.gravar`: uma preferência da tela, nesta instalação. No modo normal, a
/// permissão é conferida antes, no despacho.
pub(crate) fn gravar_da_tela(chave: &str, valor: &str) -> Res<()> {
    conferir_da_tela(chave)?;
    if valor.len() > 64 {
        return Err(Erro::valor("Valor de preferência inválido."));
    }
    definir_meta(chave, valor)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn preferencias_da_instalacao_nos_dois_modos() {
        let pasta = std::env::temp_dir().join(format!("baiacu-pref-{}", std::process::id()));
        // SAFETY: o teste roda sozinho neste processo de teste para esta variável.
        unsafe { std::env::set_var("NFSE_PERFIS_CLIENTE", &pasta) };
        // Modo normal: as chaves da tela valem; o ambiente fica com o prestador, não aqui.
        gravar_da_tela("ui.pdf_nativo", "0").unwrap();
        assert_eq!(ler_da_tela("ui.pdf_nativo", "").unwrap(), "0");
        assert!(gravar_da_tela("ambiente.12345678000199", "2").is_err());
        assert!(gravar_da_tela("atualizacao", "{}").is_err());
        no_cliente(|| {
            // O mesmo arquivo nos dois modos.
            assert_eq!(ler_da_tela("ui.pdf_nativo", "").unwrap(), "0");
            gravar_da_tela("ui.pdf_nativo", "1").unwrap();
            definir_meta("ui.aparencia", "{\"fundo\":\"#ffffff\"}").unwrap();
            assert_eq!(meta("ui.aparencia").unwrap(), "{\"fundo\":\"#ffffff\"}");
            gravar_da_tela("ambiente.12345678000199", "2").unwrap();
            assert!(gravar_da_tela("ambiente.123", "2").is_err());
            assert!(gravar_da_tela("ambiente.../x", "2").is_err());
        });
        assert!(!ativas());
        assert_eq!(ler_da_tela("ui.pdf_nativo", "").unwrap(), "1");
        let gravado = fs::read_to_string(pasta.join(NOME)).unwrap();
        assert!(gravado.contains("ui.pdf_nativo"));
        // A animação de cada usuário, ao lado da do computador.
        gravar_da_tela("ui.animacao_login.u7", "0").unwrap();
        gravar_da_tela("ui.animacao_login.0123456789ab.u7", "1").unwrap();
        assert_eq!(ler_da_tela("ui.animacao_login.u7", "").unwrap(), "0");
        assert_eq!(usuario_da_preferencia("ui.animacao_login.0123456789ab.u7"), Some(7));
        // A tarja de produção é só de cada usuário: sem o usuário, a chave não existe.
        gravar_da_tela("ui.tarja_producao.u7", "0").unwrap();
        gravar_da_tela("ui.tarja_producao.0123456789ab.u7", "0").unwrap();
        assert_eq!(ler_da_tela("ui.tarja_producao.u7", "").unwrap(), "0");
        assert_eq!(ler_da_tela("ui.tarja_producao.u8", "").unwrap(), "");
        assert_eq!(usuario_da_preferencia("ui.tarja_producao.u7"), Some(7));
        assert!(gravar_da_tela("ui.tarja_producao", "0").is_err());
        // Até onde cada usuário viu as Notícias, e a chave do computador que liga ou desliga.
        gravar_da_tela("ui.noticias_vistas.u7", "2026-12-08T15:42").unwrap();
        gravar_da_tela("ui.noticias_vistas.0123456789ab.u7", "2026-12-08T15:42").unwrap();
        assert_eq!(usuario_da_preferencia("ui.noticias_vistas.u7"), Some(7));
        assert!(gravar_da_tela("ui.noticias_vistas.", "x").is_err());
        assert!(gravar_da_tela("ui.noticias_vistas", "x").is_err());
        gravar_da_tela("ui.noticias", "0").unwrap();
        assert_eq!(permissao_para_gravar("ui.noticias"), Some("config.geral"));
        for ruim in [
            "ui.animacao_login.",
            "ui.animacao_login.u",
            "ui.animacao_login.7",
            "ui.animacao_login.ABCDEF123456.u7",
            "ui.animacao_login.0123456789ab.u7.x",
            "ui.animacao_login.../u7",
        ] {
            assert_eq!(usuario_da_preferencia(ruim), None, "{ruim}");
            assert!(gravar_da_tela(ruim, "1").is_err(), "{ruim}");
        }
        // Valor antigo por prestador vale até a instalação ter o seu.
        alterar("ui.minimizar_ao_fechar.12345678000199", |v| {
            "1".clone_into(v);
            Ok(())
        })
        .unwrap();
        assert_eq!(ler_da_tela("ui.minimizar_ao_fechar", "12.345.678/0001-99").unwrap(), "1");
        gravar_da_tela("ui.minimizar_ao_fechar", "0").unwrap();
        assert_eq!(ler_da_tela("ui.minimizar_ao_fechar", "12345678000199").unwrap(), "0");
        let _ = fs::remove_dir_all(&pasta);
    }
}
