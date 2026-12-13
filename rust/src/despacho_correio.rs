//! Porta do núcleo: e-mail e o editor de texto rico (ver `despacho`).
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::correio;
use crate::despacho::{js, logico, texto, texto_ou};
use crate::despacho_local::{senha, settings};
use crate::erro::Res;

pub fn executar(metodo: &str, a: &Value) -> Option<Res<Value>> {
    Some(match metodo {
        "danfse.gerar" => (|| {
            let xml = crate::despacho::bytes_b64(a, "xml")?.unwrap_or_default();
            js(STANDARD.encode(crate::danfse::gerar(
                &xml,
                logico(a, "cancelada"),
                logico(a, "substituida"),
            )?))
        })(),
        // ---- configuração ---------------------------------------------------------------- //
        "correio.get_settings" => (|| js(correio::get_email_settings(texto(a, "prestador")?)?))(),
        "correio.save_settings" => (|| {
            let s = settings(a)?.unwrap_or_default();
            js(correio::save_email_settings(
                texto(a, "prestador")?,
                &s,
                senha(a),
            )?)
        })(),

        // ---- envio ----------------------------------------------------------------------- //
        "correio.testar" => (|| {
            let s = settings(a)?;
            correio::testar_email_settings(
                texto(a, "prestador")?,
                s.as_ref(),
                senha(a),
                texto_ou(a, "destinatario", ""),
            )
        })(),
        "correio.enviar_nfse" => (|| {
            correio::enviar_nfse_email(
                texto(a, "prestador")?,
                texto(a, "tomador")?,
                texto(a, "chave")?,
                texto_ou(a, "ambiente", ""),
            )
        })(),
        "correio.encerrar_smtp" => {
            correio::encerrar_smtp();
            Ok(Value::Null)
        }


        _ => return None,
    })
}
