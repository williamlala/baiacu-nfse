//! A pasta escolhida no instalador, conferida e protegida sem rodar programa nenhum.
//!
//! Os instaladores (Inno Setup, `compilacao\instalador\pasta.iss`) carregam esta biblioteca da
//! pasta temporária deles e chamam as funções direto, no próprio processo. Até a 1.1.1.2 eles
//! rodavam o `baiacu-atualizador.exe` de lá, e um antivírus ou uma política do Windows (como o
//! AppLocker) que barra programas na pasta temporária impedia a instalação.
//!
//! As regras são as de `baiacu_atualizador::pasta`, as mesmas que os serviços conhecem. Textos
//! entram e saem em UTF-16 terminado em NUL; a resposta vai para o buffer de quem chama, cortada
//! na capacidade informada (em caracteres, contando o NUL). Nenhuma função deixa um pânico
//! atravessar para o instalador.
#![cfg(windows)]

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
};

use baiacu_atualizador::pasta::{self, Produto};

/// A pasta serve, ou a ação deu certo.
const SERVE: i32 = 0;
/// A pasta não serve: o motivo está na resposta.
const RECUSADA: i32 = 1;
/// A ação não terminou: o motivo está na resposta.
const FALHOU: i32 = 2;
/// Parâmetro ausente ou desconhecido.
const INVALIDO: i32 = 3;

/// Versão desta interface. O instalador chama primeiro para saber se a biblioteca carregou.
#[unsafe(no_mangle)]
pub extern "C" fn baiacu_pasta_versao() -> i32 {
    1
}

/// Confere se `pasta` pode receber o `produto` (`baiacu` ou `servidor`). Devolve SERVE ou
/// RECUSADA, com o motivo para quem instala na resposta.
///
/// # Safety
/// `produto` e `pasta` são textos UTF-16 terminados em NUL (ou nulos); `saida` tem espaço para
/// `capacidade` caracteres (ou é nula).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn baiacu_pasta_conferir(produto: *const u16, pasta: *const u16, saida: *mut u16, capacidade: i32) -> i32 {
    // SAFETY: as garantias de quem chama valem para todos os ponteiros.
    unsafe {
        responder(saida, capacidade, FALHOU, || {
            let (Some(produto), Some(pasta)) = (produto_de(produto), texto(pasta)) else {
                return (INVALIDO, "Parâmetros inválidos.".into());
            };
            match pasta::conferir(Path::new(&pasta), produto) {
                Ok(()) => (SERVE, String::new()),
                Err(motivo) => (RECUSADA, motivo),
            }
        })
    }
}

/// Protege `pasta` fora de Arquivos de Programas (dono Administradores; só o Windows e os
/// administradores alteram). Devolve SERVE ou FALHOU, com o motivo na resposta.
///
/// # Safety
/// Como em `baiacu_pasta_conferir`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn baiacu_pasta_proteger(pasta: *const u16, saida: *mut u16, capacidade: i32) -> i32 {
    // SAFETY: as garantias de quem chama valem para todos os ponteiros.
    unsafe {
        responder(saida, capacidade, FALHOU, || {
            let Some(pasta) = texto(pasta) else {
                return (INVALIDO, "Parâmetros inválidos.".into());
            };
            match pasta::proteger(Path::new(&pasta)) {
                Ok(()) => (SERVE, String::new()),
                Err(erro) => (FALHOU, erro.to_string()),
            }
        })
    }
}

/// As pastas que servem no lugar de `pasta`, já conferidas, uma por linha (`\n`), da mais
/// indicada para a menos. Devolve quantas são (0 a 2), ou um número negativo: -FALHOU ou
/// -INVALIDO, com o motivo na resposta.
///
/// # Safety
/// Como em `baiacu_pasta_conferir`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn baiacu_pasta_sugerir(produto: *const u16, pasta: *const u16, saida: *mut u16, capacidade: i32) -> i32 {
    // SAFETY: as garantias de quem chama valem para todos os ponteiros.
    unsafe {
        responder(saida, capacidade, -FALHOU, || {
            let (Some(produto), Some(pasta)) = (produto_de(produto), texto(pasta)) else {
                return (-INVALIDO, "Parâmetros inválidos.".into());
            };
            let lista: Vec<PathBuf> = pasta::sugestoes(Path::new(&pasta), produto);
            let linhas: Vec<String> = lista.iter().map(|p| p.display().to_string()).collect();
            (linhas.len() as i32, linhas.join("\n"))
        })
    }
}

/// 1 quando o AppLocker está barrando programas neste computador; 0 quando não.
#[unsafe(no_mangle)]
pub extern "C" fn baiacu_pasta_applocker() -> i32 {
    catch_unwind(pasta::applocker_ativo).map_or(0, i32::from)
}

/// Roda `acao` sem deixar um pânico escapar (vira `se_parar`) e grava o texto dela na resposta.
///
/// # Safety
/// `saida` tem espaço para `capacidade` caracteres, ou é nula.
unsafe fn responder(saida: *mut u16, capacidade: i32, se_parar: i32, acao: impl FnOnce() -> (i32, String)) -> i32 {
    let (codigo, texto) = catch_unwind(AssertUnwindSafe(acao))
        .unwrap_or_else(|_| (se_parar, "A conferência da pasta parou por um erro inesperado.".into()));
    // SAFETY: repassa as garantias de quem chama.
    unsafe { escrever(saida, capacidade, &texto) };
    codigo
}

/// Copia `texto` para a resposta, terminado em NUL e cortado na capacidade (sem partir um
/// caractere em dois).
///
/// # Safety
/// `saida` tem espaço para `capacidade` caracteres, ou é nula.
unsafe fn escrever(saida: *mut u16, capacidade: i32, texto: &str) {
    if saida.is_null() || capacidade <= 0 {
        return;
    }
    let mut unidades: Vec<u16> = texto.encode_utf16().collect();
    let limite = capacidade as usize - 1;
    if unidades.len() > limite {
        unidades.truncate(limite);
        if unidades.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
            unidades.pop();
        }
    }
    // SAFETY: `unidades.len() + 1 <= capacidade`, o espaço garantido por quem chama.
    unsafe {
        std::ptr::copy_nonoverlapping(unidades.as_ptr(), saida, unidades.len());
        *saida.add(unidades.len()) = 0;
    }
}

/// Um texto UTF-16 terminado em NUL. `None` quando nulo ou inválido.
///
/// # Safety
/// `p` é nulo ou aponta para um texto terminado em NUL.
unsafe fn texto(p: *const u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: o texto termina em NUL (garantia de quem chama).
    let unidades = unsafe {
        let tamanho = (0..).take_while(|&i| *p.add(i) != 0).count();
        std::slice::from_raw_parts(p, tamanho)
    };
    String::from_utf16(unidades).ok().map(|t| t.trim().to_string())
}

/// # Safety
/// Como em `texto`.
unsafe fn produto_de(p: *const u16) -> Option<Produto> {
    // SAFETY: repassa as garantias de quem chama.
    unsafe { texto(p) }.and_then(|t| Produto::de(&t))
}
