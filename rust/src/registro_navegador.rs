//! O `registro` do núcleo no navegador (WebAssembly): as mesmas funções, sem arquivo. Lá só
//! rodam as operações puras; o log do Baiacu pelo navegador é o do servidor (a tela manda a
//! trilha e os avisos pela conexão).
use std::path::PathBuf;

pub fn info(_nome: &str, _msg: &str) {}

pub fn aviso(_nome: &str, _msg: &str) {}

pub fn erro(_nome: &str, _msg: &str) {}

/// Não há pasta no navegador: o que procura arquivos ali não acha nada.
pub(crate) fn pasta_logs_dados() -> PathBuf {
    PathBuf::new()
}
