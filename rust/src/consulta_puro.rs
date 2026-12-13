//! Os endereços da consulta pública da NFS-e: sem rede nem arquivo, rodam também no Baiacu
//! pelo navegador.
use crate::texto::aparar;

/// Link público da consulta de NFS-e, de acordo com o ambiente da emissão. Sem ambiente válido,
/// assume produção.
pub fn url_consulta_nfse(ambiente: &str) -> &'static str {
    if aparar(ambiente) == "2" {
        "https://www.producaorestrita.nfse.gov.br/consultapublica"
    } else {
        "https://www.nfse.gov.br/consultapublica"
    }
}

/// Link da consulta pública que já abre NA NOTA (chave na própria URL).
pub fn url_consulta_nfse_completa(chave: &str, ambiente: &str) -> String {
    let host = if aparar(ambiente) == "2" {
        "www.producaorestrita.nfse.gov.br"
    } else {
        "www.nfse.gov.br"
    };
    format!("https://{host}/ConsultaPublica/?tpc=1&chave={chave}")
}
