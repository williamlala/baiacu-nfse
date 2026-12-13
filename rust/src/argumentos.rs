//! Leitura dos argumentos das operações e a resposta da porta (`{"ok"}` / `{"erro"}`): o mesmo
//! formato no Windows, no servidor e no navegador.
use serde_json::{Value, json};

use crate::erro::{Erro, Res};

pub fn envelope(resultado: Res<Value>) -> Value {
    match resultado {
        Ok(v) => json!({ "ok": v }),
        Err(e) => match e.dados {
            Some(d) => json!({ "erro": { "tipo": e.tipo, "msg": e.msg, "dados": d } }),
            None => json!({ "erro": { "tipo": e.tipo, "msg": e.msg } }),
        },
    }
}

pub fn texto<'a>(a: &'a Value, nome: &str) -> Res<&'a str> {
    a.get(nome)
        .and_then(Value::as_str)
        .ok_or_else(|| Erro::valor(format!("argumento '{nome}' ausente")))
}

pub fn texto_ou<'a>(a: &'a Value, nome: &str, padrao: &'a str) -> &'a str {
    a.get(nome).and_then(Value::as_str).unwrap_or(padrao)
}

pub fn inteiro(a: &Value, nome: &str) -> Res<i64> {
    a.get(nome)
        .and_then(Value::as_i64)
        .ok_or_else(|| Erro::valor(format!("argumento '{nome}' ausente")))
}

pub fn logico(a: &Value, nome: &str) -> bool {
    a.get(nome).and_then(Value::as_bool).unwrap_or(false)
}

pub fn lista_de_textos(a: &Value, nome: &str) -> Vec<String> {
    a.get(nome)
        .and_then(Value::as_array)
        .map(|v| {
            v.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn js<T: serde::Serialize>(v: T) -> Res<Value> {
    Ok(serde_json::to_value(v)?)
}

pub fn numero(a: &Value, nome: &str, padrao: f64) -> f64 {
    a.get(nome).and_then(Value::as_f64).unwrap_or(padrao)
}

/// Lista de pares (código, rótulo) como a tela recebe: `[[código, rótulo], …]`.
pub fn pares(v: &[(String, String)]) -> Value {
    json!(v.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>())
}
