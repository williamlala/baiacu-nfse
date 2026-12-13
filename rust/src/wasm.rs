//! O núcleo no navegador (WebAssembly): só as operações de `despacho_local`, as mesmas do
//! programa no Windows. A tela (lib/flutter/nucleo_wasm.dart) escreve o método e os argumentos
//! (JSON) na memória daqui, chama `nfse_chamar` e lê a resposta, no envelope `{"ok"}` /
//! `{"erro"}` de sempre. Tudo síncrono: o `ja()` da tela responde na hora, como no Windows.
use std::cell::RefCell;

use serde_json::{Value, json};

thread_local! {
    /// A última resposta, até a tela ler (o navegador roda o núcleo numa linha só).
    static RESPOSTA: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// A data de hoje na tela (AAAA-MM-DD): o núcleo do navegador não tem relógio.
    static HOJE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// A tela informa a data antes de cada chamada (vale também depois da meia-noite).
#[unsafe(no_mangle)]
pub extern "C" fn nfse_hoje(ano: u32, mes: u32, dia: u32) {
    HOJE.with(|h| *h.borrow_mut() = format!("{ano:04}-{mes:02}-{dia:02}"));
}

pub(crate) fn hoje() -> String {
    HOJE.with(|h| h.borrow().clone())
}

fn responder(valor: &Value) -> usize {
    let bytes = serde_json::to_vec(valor).unwrap_or_default();
    RESPOSTA.with(|r| {
        let mut r = r.borrow_mut();
        *r = bytes;
        r.len()
    })
}

/// Espaço para a tela escrever `tamanho` bytes; devolvido com [nfse_liberar].
#[unsafe(no_mangle)]
pub extern "C" fn nfse_alocar(tamanho: usize) -> *mut u8 {
    let mut espaco = Vec::<u8>::with_capacity(tamanho.max(1));
    let ponteiro = espaco.as_mut_ptr();
    std::mem::forget(espaco);
    ponteiro
}

/// # Safety
/// `ponteiro` e `tamanho` vêm de um [nfse_alocar] ainda não liberado.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nfse_liberar(ponteiro: *mut u8, tamanho: usize) {
    // SAFETY: o espaço foi criado por `nfse_alocar` com essa capacidade.
    drop(unsafe { Vec::from_raw_parts(ponteiro, 0, tamanho.max(1)) });
}

/// Onde está a última resposta (o tamanho é o que a chamada devolveu).
#[unsafe(no_mangle)]
pub extern "C" fn nfse_resposta() -> *const u8 {
    RESPOSTA.with(|r| r.borrow().as_ptr())
}

/// Os métodos que este núcleo atende (JSON); o resto a tela pede ao servidor.
#[unsafe(no_mangle)]
pub extern "C" fn nfse_metodos() -> usize {
    responder(&json!(crate::despacho_local::METODOS))
}

/// # Safety
/// Os dois trechos estão na memória deste módulo, escritos pela tela (UTF-8).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nfse_chamar(
    metodo: *const u8,
    metodo_tamanho: usize,
    args: *const u8,
    args_tamanho: usize,
) -> usize {
    // SAFETY: a tela escreveu os dois trechos nos espaços de `nfse_alocar`.
    let (metodo, args) = unsafe {
        (
            std::slice::from_raw_parts(metodo, metodo_tamanho),
            std::slice::from_raw_parts(args, args_tamanho),
        )
    };
    let metodo = std::str::from_utf8(metodo).unwrap_or_default();
    let args: Value = serde_json::from_slice(args).unwrap_or(Value::Null);
    let resposta = match crate::despacho_local::despachar(metodo, &args) {
        Some(resultado) => crate::argumentos::envelope(resultado),
        None => json!({ "erro": {
            "tipo": "ForaDoNavegador",
            "msg": "Esta operação não roda no núcleo do navegador.",
        } }),
    };
    responder(&resposta)
}
