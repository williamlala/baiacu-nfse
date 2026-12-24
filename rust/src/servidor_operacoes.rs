//! Operações recentes do servidor, para o painel acompanhar em tempo real.
//!
//! Só ações que alteram dados ou têm efeito fora do Baiacu entram na lista. Consultas e
//! pesquisas ficam de fora para a lista mostrar o que importa sem virar ruído.
use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::{Value, json};

const LIMITE: usize = 400;
const LIMITE_NOMES: usize = 512;
/// Segundos em que a mesma ação, repetida pelo mesmo computador, vira uma linha só.
const REPETICAO: i64 = 60;

#[derive(Clone, Serialize)]
pub struct Operacao {
    pub seq: u64,
    /// Segundos desde 1970 (UTC).
    pub quando: i64,
    pub operador: String,
    pub computador: String,
    pub prestador: String,
    pub acao: String,
    pub falhou: bool,
}

#[derive(Default)]
struct Fila {
    seq: u64,
    itens: VecDeque<Operacao>,
    nomes: HashMap<String, String>,
}

fn fila() -> MutexGuard<'static, Fila> {
    static FILA: OnceLock<Mutex<Fila>> = OnceLock::new();
    FILA.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn agora() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn limpo(texto: &str, maximo: usize) -> String {
    texto.chars().filter(|c| !c.is_control()).take(maximo).collect()
}

/// Acrescenta uma operação. O prestador chega como documento e vira o nome cadastrado.
pub fn registrar(operador: &str, computador: &str, prestador: &str, acao: &str, falhou: bool) {
    let prestador = if prestador.is_empty() { String::new() } else { nome_prestador(prestador) };
    let mut fila = fila();
    let operacao = Operacao {
        seq: fila.seq + 1,
        quando: agora(),
        operador: limpo(operador, 80),
        computador: limpo(computador, 80),
        prestador: limpo(&prestador, 120),
        acao: limpo(acao, 160),
        falhou,
    };
    // Um computador que tenta de novo a cada poucos segundos (aguardando aprovação, por
    // exemplo) não enche a lista com a mesma linha.
    if fila.itens.back().is_some_and(|ultima| {
        ultima.operador == operacao.operador
            && ultima.computador == operacao.computador
            && ultima.prestador == operacao.prestador
            && ultima.acao == operacao.acao
            && ultima.falhou == operacao.falhou
            && operacao.quando - ultima.quando < REPETICAO
    }) {
        return;
    }
    fila.seq += 1;
    if fila.itens.len() >= LIMITE {
        fila.itens.pop_front();
    }
    fila.itens.push_back(operacao);
}

/// As operações posteriores a `seq` (todas as guardadas quando `seq` é 0), da mais antiga à
/// mais recente, e o número da última.
pub fn desde(seq: u64) -> Value {
    let fila = fila();
    let novas: Vec<&Operacao> = fila.itens.iter().filter(|o| o.seq > seq).collect();
    json!({"operacoes": novas, "seq": fila.seq})
}

/// Nome do prestador para a lista. Sem acesso ao cadastro, mostra o documento formatado.
fn nome_prestador(documento: &str) -> String {
    if let Some(nome) = fila().nomes.get(documento) {
        return nome.clone();
    }
    let nome = crate::cadastro::nome_prestador(documento)
        .ok()
        .filter(|nome| !nome.trim().is_empty())
        .unwrap_or_else(|| crate::texto::format_documento(documento));
    let mut fila = fila();
    if fila.nomes.len() >= LIMITE_NOMES {
        fila.nomes.clear();
    }
    fila.nomes.insert(documento.to_owned(), nome.clone());
    nome
}

/// Esquece os nomes guardados, para a lista refletir um prestador renomeado.
pub(crate) fn esquecer_nome(documento: &str) {
    fila().nomes.remove(documento);
}

/// Uma ação da lista: como ela aparece quando deu certo e quando falhou.
#[derive(Clone, Copy)]
pub(crate) struct Rotulo {
    passado: &'static str,
    infinitivo: &'static str,
}

impl Rotulo {
    pub(crate) const fn novo(passado: &'static str, infinitivo: &'static str) -> Self {
        Self { passado, infinitivo }
    }

    /// "emitiu uma NFS-e" ou "tentou emitir uma NFS-e, sem sucesso".
    pub(crate) fn frase(self, falhou: bool) -> String {
        if falhou {
            format!("tentou {}, sem sucesso", self.infinitivo)
        } else {
            self.passado.to_owned()
        }
    }
}

/// Texto da ação para os métodos do aplicativo que entram na lista.
pub(crate) fn rotulo(metodo: &str) -> Option<Rotulo> {
    let (passado, infinitivo) = match metodo {
        "emissao.emitir" => ("emitiu uma NFS-e", "emitir uma NFS-e"),
        "emissao.reenviar_pendente" => ("reenviou uma DPS pendente", "reenviar uma DPS pendente"),
        "emissao.cancelar_pendente" => ("cancelou um envio pendente", "cancelar um envio pendente"),
        "emissao.cancelar_nfse" => ("cancelou uma NFS-e", "cancelar uma NFS-e"),
        "emissao.marcar_substituida" => ("substituiu uma NFS-e", "substituir uma NFS-e"),
        "correio.enviar_nfse" => ("enviou uma NFS-e por e-mail", "enviar uma NFS-e por e-mail"),
        "cadastro.save_tomador_form" => ("salvou um cliente", "salvar um cliente"),
        "cadastro.rename_tomador" => ("renomeou um cliente", "renomear um cliente"),
        "cadastro.delete_tomador" => ("excluiu um cliente", "excluir um cliente"),
        "cadastro.save_servico" => ("salvou um serviço do cliente", "salvar um serviço do cliente"),
        "cadastro.delete_servico" => ("excluiu um serviço do cliente", "excluir um serviço do cliente"),
        "cadastro.add_grupo" | "cadastro.rename_grupo" | "cadastro.remove_grupo" | "cadastro.set_tomador_grupo" => ("alterou os grupos de clientes", "alterar os grupos de clientes"),
        "clientes.importar_planilha" => ("importou clientes de uma planilha", "importar clientes de uma planilha"),
        "clientes.exportar_planilha" => ("exportou os clientes para uma planilha", "exportar os clientes para uma planilha"),
        "exportacao.xmls_zip" | "exportacao.xlsx" | "exportacao.csv" | "exportacao.pdf" | "exportacao.cofre_zip" | "exportacao.lotes_zip" => ("exportou notas ou relatórios", "exportar notas ou relatórios"),
        "cofre.sincronizar" | "cofre.sincronizar_varios" => ("sincronizou o Cofre", "sincronizar o Cofre"),
        "cadastro.create_prestador" | "cadastro.create_prestador_com_certificado" => ("cadastrou um prestador", "cadastrar um prestador"),
        "cadastro.save_prestador_form" => ("alterou o cadastro do prestador", "alterar o cadastro do prestador"),
        "cadastro.delete_prestador" => ("excluiu um prestador", "excluir um prestador"),
        "cadastro.save_tributos" => ("alterou os tributos do prestador", "alterar os tributos do prestador"),
        "cadastro.import_certificate" | "cadastro.import_certificate_procurador" => ("importou um certificado", "importar um certificado"),
        "cadastro.delete_certificate" => ("excluiu um certificado", "excluir um certificado"),
        "correio.save_settings" => ("alterou a configuração de e-mail", "alterar a configuração de e-mail"),
        "cadastro.set_ambiente" => ("trocou o ambiente de emissão", "trocar o ambiente de emissão"),
        "cadastro.set_serie" | "cadastro.set_proximo_dps" | "cadastro.salvar_numeracao" => ("alterou a numeração da DPS", "alterar a numeração da DPS"),
        "cofre.salvar_config" => ("alterou a sincronização do Cofre", "alterar a sincronização do Cofre"),
        "backup.fazer" => ("fez um backup", "fazer um backup"),
        "backup.restaurar" | "banco.restaurar_de" => ("restaurou um backup", "restaurar um backup"),
        "chaves.trocar_senha_mestra" => ("trocou a senha mestra", "trocar a senha mestra"),
        "usuarios.criar" => ("adicionou um usuário", "adicionar um usuário"),
        "usuarios.excluir" => ("excluiu um usuário", "excluir um usuário"),
        "usuarios.promover" | "usuarios.rebaixar" => ("mudou o nível de um usuário", "mudar o nível de um usuário"),
        "usuarios.definir_ativo" => ("ativou ou desativou um usuário", "ativar ou desativar um usuário"),
        "usuarios.redefinir_senha" => ("redefiniu a senha de um usuário", "redefinir a senha de um usuário"),
        "usuarios.redefinir_codigo" => ("redefiniu o código de autorização de um usuário", "redefinir o código de autorização de um usuário"),
        "usuarios.vincular_prestador" | "usuarios.desvincular_prestador" => ("mudou os prestadores de um usuário", "mudar os prestadores de um usuário"),
        "pagamentos.salvar_mes" => ("lançou um saldo devedor", "lançar um saldo devedor"),
        "pagamentos.renomear_lancamento" => ("mudou o nome de um lançamento", "mudar o nome de um lançamento"),
        "pagamentos.salvar_conta" => ("salvou uma conta de pagamento", "salvar uma conta de pagamento"),
        "pagamentos.cancelar_conta" => ("cancelou lançamentos em Pagamentos", "cancelar lançamentos em Pagamentos"),
        "pagamentos.reabrir_conta" => ("reabriu lançamentos em Pagamentos", "reabrir lançamentos em Pagamentos"),
        "pagamentos.excluir_conta" => ("excluiu lançamentos em Pagamentos", "excluir lançamentos em Pagamentos"),
        "pagamentos.resolver_pendencia" => ("resolveu uma pendência em Pagamentos", "resolver uma pendência em Pagamentos"),
        "pagamentos.salvar_registro" => ("mudou os pagamentos de um registro", "mudar os pagamentos de um registro"),
        "pagamentos.estornar_pagamento" => ("estornou um pagamento", "estornar um pagamento"),
        "pagamentos.incluir_credito" => ("incluiu crédito de um cliente", "incluir crédito de um cliente"),
        "pagamentos.descontar_credito" => ("descontou crédito de um cliente", "descontar crédito de um cliente"),
        "lotes.salvar" => ("salvou um modelo de lote", "salvar um modelo de lote"),
        "lotes.excluir" => ("excluiu um modelo de lote", "excluir um modelo de lote"),
        "lotes.iniciar" => ("iniciou uma emissão em lote", "iniciar uma emissão em lote"),
        "lotes.retransmitir" => ("retransmitiu um lote", "retransmitir um lote"),
        "lotes.finalizar" => ("concluiu um lote", "concluir um lote"),
        "catalogo.atualizar_tabelas" => ("atualizou as tabelas tributárias", "atualizar as tabelas tributárias"),
        "redutor.atualizar" => ("atualizou o IPCA do redutor social", "atualizar o IPCA do redutor social"),
        "redutor.definir_oficial" => ("informou o valor oficial do redutor social", "informar o valor oficial do redutor social"),
        "catalogo.escolher_versao" => ("escolheu a versão de uma tabela tributária", "escolher a versão de uma tabela tributária"),
        "registro.configurar" => ("alterou a configuração dos logs", "alterar a configuração dos logs"),
        _ => return None,
    };
    Some(Rotulo::novo(passado, infinitivo))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn guarda_as_mais_recentes_e_entrega_so_as_novas() {
        let inicio = fila().seq;
        for i in 0..(LIMITE + 5) {
            registrar("ANA", "PC-1", "", &format!("ação {i}"), false);
        }
        // A mesma ação repetida logo em seguida não gera outra linha.
        registrar("ANA", "PC-1", "", &format!("ação {}", LIMITE + 4), false);
        let tudo = desde(0);
        let lista = tudo["operacoes"].as_array().unwrap();
        assert_eq!(lista.len(), LIMITE);
        let ultimo = tudo["seq"].as_u64().unwrap();
        assert_eq!(ultimo, inicio + (LIMITE + 5) as u64);
        registrar("BIA", "PC-2", "", "salvou um cliente", true);
        let novas = desde(ultimo);
        let novas = novas["operacoes"].as_array().unwrap();
        assert_eq!(novas.len(), 1);
        assert_eq!(novas[0]["operador"], "BIA");
        assert_eq!(novas[0]["falhou"], true);
    }

    #[test]
    fn so_acoes_que_alteram_dados_tem_rotulo() {
        let emitir = rotulo("emissao.emitir").unwrap();
        assert_eq!(emitir.frase(false), "emitiu uma NFS-e");
        assert_eq!(emitir.frase(true), "tentou emitir uma NFS-e, sem sucesso");
        assert!(rotulo("cofre.listar").is_none());
        assert!(rotulo("consulta.page_nfse_index").is_none());
    }
}
