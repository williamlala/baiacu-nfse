//! Núcleo do Baiacu NFS-e: as regras do programa (banco cifrado, cadastros, emissão, Cofre…),
//! sem tela. A tela (Flutter) entra pelo `ffi`.
pub mod argumentos;
pub mod cadastro_puro;
pub mod consulta_puro;
pub mod correio_puro;
pub mod despacho_local;
#[cfg(target_arch = "wasm32")]
mod wasm;
#[cfg(not(target_arch = "wasm32"))]
pub mod ajuda;
pub mod aparencia;
#[cfg(not(target_arch = "wasm32"))]
pub mod assinatura;
#[cfg(not(target_arch = "wasm32"))]
pub mod atualizacao;
#[cfg(not(target_arch = "wasm32"))]
pub mod backup;
#[cfg(not(target_arch = "wasm32"))]
mod backup_auto;
#[cfg(not(target_arch = "wasm32"))]
pub mod banco;
pub mod busca;
#[cfg(not(target_arch = "wasm32"))]
pub mod cadastro;
#[cfg(not(target_arch = "wasm32"))]
pub mod caminhos;
#[cfg(all(windows, not(target_arch = "wasm32")))]
pub mod dados_windows;
pub mod catalogo;
#[cfg(not(target_arch = "wasm32"))]
pub mod catalogo_fontes;
#[cfg(not(target_arch = "wasm32"))]
pub mod certificado;
#[cfg(not(target_arch = "wasm32"))]
pub mod chaves;
#[cfg(not(target_arch = "wasm32"))]
pub mod clientes_planilha;
#[cfg(not(target_arch = "wasm32"))]
pub mod cofre;
#[cfg(not(target_arch = "wasm32"))]
mod contexto_cliente;
#[cfg(not(target_arch = "wasm32"))]
pub mod config_dps;
#[cfg(not(target_arch = "wasm32"))]
pub mod consulta;
#[cfg(not(target_arch = "wasm32"))]
pub mod correio;
#[cfg(not(target_arch = "wasm32"))]
mod dashboard;
#[cfg(not(target_arch = "wasm32"))]
pub mod danfse;
#[cfg(not(target_arch = "wasm32"))]
pub mod danfse_dados;
#[cfg(not(target_arch = "wasm32"))]
pub mod despacho;
#[cfg(not(target_arch = "wasm32"))]
pub mod despacho_cadastro;
#[cfg(not(target_arch = "wasm32"))]
pub mod despacho_cofre;
#[cfg(not(target_arch = "wasm32"))]
pub mod despacho_correio;
#[cfg(not(target_arch = "wasm32"))]
pub mod despacho_diversos;
#[cfg(not(target_arch = "wasm32"))]
pub mod despacho_emissao;
#[cfg(not(target_arch = "wasm32"))]
pub mod despacho_exportacao;
#[cfg(not(target_arch = "wasm32"))]
pub mod doacao;
#[cfg(not(target_arch = "wasm32"))]
pub mod dps_xml;
pub mod email_delta;
#[cfg(not(target_arch = "wasm32"))]
pub mod emissao;
pub mod erro;
#[cfg(not(target_arch = "wasm32"))]
pub mod exportacao;
#[cfg(not(target_arch = "wasm32"))]
pub mod ffi;
pub mod html_preview;
#[cfg(not(target_arch = "wasm32"))]
pub mod ini;
pub mod jsonpy;
#[cfg(not(target_arch = "wasm32"))]
pub mod ibs_cbs;
#[cfg(not(target_arch = "wasm32"))]
pub mod leiaute;
#[cfg(not(target_arch = "wasm32"))]
pub mod lotes;
#[cfg(not(target_arch = "wasm32"))]
pub mod noticias;
#[cfg(not(target_arch = "wasm32"))]
pub mod leitor_pdf;
#[cfg(not(target_arch = "wasm32"))]
pub mod pagamentos;
#[cfg(not(target_arch = "wasm32"))]
pub mod parametros_municipais;
#[cfg(not(target_arch = "wasm32"))]
pub mod pdf;
#[cfg(not(target_arch = "wasm32"))]
pub mod planilha;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod preferencias_locais;
pub mod pyfmt;
#[cfg(not(target_arch = "wasm32"))]
pub mod qr_danfse;
#[cfg(not(target_arch = "wasm32"))]
pub mod redutor_social;
#[cfg(not(target_arch = "wasm32"))]
pub mod rede;
#[cfg(not(target_arch = "wasm32"))]
pub mod rede_tls;
#[cfg(not(target_arch = "wasm32"))]
pub mod registro;
#[cfg(target_arch = "wasm32")]
#[path = "registro_navegador.rs"]
pub mod registro;
#[cfg(not(target_arch = "wasm32"))]
pub mod relogio;
pub mod reforma;
#[cfg(not(target_arch = "wasm32"))]
pub mod registros;
#[cfg(not(target_arch = "wasm32"))]
pub mod relatorio_pdf;
#[cfg(not(target_arch = "wasm32"))]
pub mod resumo_dps;
#[cfg(not(target_arch = "wasm32"))]
pub mod segredos;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
pub mod servidor;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
pub mod servidor_computadores;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
pub mod servidor_postgres;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
pub mod servidor_operacoes;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
pub mod servidor_regras;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
pub mod servidor_transferencias;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
pub mod servidor_painel;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
mod servidor_sessoes;
#[cfg(all(feature = "servidor", not(target_arch = "wasm32")))]
mod servidor_respostas;
pub mod texto;
#[cfg(not(target_arch = "wasm32"))]
pub mod usuarios;
#[cfg(not(target_arch = "wasm32"))]
pub mod permissoes;
#[cfg(not(target_arch = "wasm32"))]
pub mod validacao;
pub mod vencimento;
#[cfg(not(target_arch = "wasm32"))]
pub mod xml;
#[cfg(not(target_arch = "wasm32"))]
pub mod xsd;

pub fn versao() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
