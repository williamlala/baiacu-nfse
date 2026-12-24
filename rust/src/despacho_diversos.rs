//! Porta do núcleo: aparência, consultas online, registros e backup (ver `despacho`).
use serde_json::{Value, json};

use crate::despacho::{lista_de_textos, logico, texto, texto_ou};
use crate::erro::Res;
use crate::{aparencia, backup, cadastro, consulta, registros};


pub fn executar(metodo: &str, a: &Value, avisar: crate::despacho::Avisar) -> Option<Res<Value>> {
    Some(match metodo {
        "pdf.aquecer_danfse" => {
            crate::danfse::aquecer();
            Ok(Value::Null)
        }
        "pdf.abrir_no_leitor" => (|| {
            Ok(json!(crate::leitor_pdf::abrir(
                texto(a, "arquivo")?,
                a.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32
            )))
        })(),
        "ajuda.info" => Ok(crate::ajuda::info()),
        // ---- doação ---------------------------------------------------------------------- //
        "doacao.info" => crate::doacao::info(),
        "doacao.apos_emissao" => {
            crate::doacao::apos_emissao(logico(a, "producao")).map(Value::Bool)
        }
        // ---- notícias do portal da NFS-e (só leitura, no processo da tela) ----------------- //
        "noticias.buscar" => crate::noticias::buscar(),
        "noticias.ler" => (|| crate::noticias::ler(texto(a, "link")?))(),
        // ---- data e hora do computador que monta a nota (só leitura) ---------------------- //
        "relogio.conferir" => Ok(crate::relogio::conferir()),
        // ---- tabelas tributárias oficiais ------------------------------------------------ //
        "catalogo.atualizar_tabelas" => crate::catalogo::atualizar_tabelas(avisar),
        // ---- redutor social da locação (IPCA e o que já foi usado no mês) ---------------- //
        "redutor.situacao" => crate::redutor_social::situacao(),
        "redutor.atualizar" => crate::redutor_social::atualizar_agora(),
        "redutor.definir_oficial" => {
            (|| crate::redutor_social::definir_oficial(texto(a, "mes")?, texto_ou(a, "valor", "")))()
        }
        "redutor.disponivel" => crate::redutor_social::disponivel(a),
        // ---- atualização --------------------------------------------------------------- //
        "atualizacao.estado" => crate::atualizacao::estado(),
        "atualizacao.configurar" => crate::atualizacao::configurar(
            a.get("automatica").and_then(Value::as_bool),
            a.get("pular").and_then(Value::as_str),
            a.get("intervalo_horas").and_then(Value::as_u64).map(|h| h as u32),
        ),
        "atualizacao.verificar" => {
            crate::atualizacao::verificar(logico(a, "automatica"), logico(a, "ao_entrar"))
        }
        "atualizacao.baixar" => crate::atualizacao::baixar(a["versao"].as_str(), avisar),
        "atualizacao.instalar" => crate::atualizacao::instalar(a["versao"].as_str()),
        "atualizacao.pelo_instalador" => {
            crate::atualizacao::pelo_instalador(a["versao"].as_str(), avisar)
        }
        // ---- preferências desta instalação (pasta database) -------------------------------- //
        "preferencias.ler" => (|| {
            Ok(json!(crate::preferencias_locais::ler_da_tela(
                texto(a, "chave")?,
                a["prestador"].as_str().unwrap_or_default(),
            )?))
        })(),
        "preferencias.gravar" => (|| {
            crate::preferencias_locais::gravar_da_tela(texto(a, "chave")?, texto(a, "valor")?)?;
            Ok(Value::Null)
        })(),
        // ---- aparência ------------------------------------------------------------------ //
        "aparencia.carregar" => {
            let (fundo, cartoes) = aparencia::carregar();
            Ok(json!({ "fundo": fundo, "cartoes": cartoes }))
        }
        "aparencia.salvar" => (|| {
            let (fundo, cartoes) = aparencia::salvar(texto(a, "fundo")?, texto(a, "cartoes")?)?;
            Ok(json!({ "fundo": fundo, "cartoes": cartoes }))
        })(),

        // ---- consultas online ----------------------------------------------------------- //
        "consulta.cep" => (|| consulta::consultar_cep(texto(a, "cep")?))(),
        "consulta.cnpj" => (|| consulta::consultar_cnpj(texto(a, "cnpj")?))(),
        "consulta.municipios" => Ok(json!(
            consulta::listar_municipios()
                .into_iter()
                .map(|(c, n, u)| json!([c, n, u]))
                .collect::<Vec<_>>()
        )),

        // ---- registros ------------------------------------------------------------------ //
        "registros.consultar" => Ok(json!(registros::consultar_registros(
            a.get("dias").and_then(Value::as_i64).unwrap_or(30),
            texto_ou(a, "termo", ""),
            logico(a, "so_erros"),
            a.get("limite").and_then(Value::as_i64).unwrap_or(2000),
            logico(a, "com_tela"),
        ))),

        // ---- backup --------------------------------------------------------------------- //
        "backup.nome_sugerido" => {
            (|| Ok(json!(backup::nome_sugerido(&lista_de_textos(a, "partes"))?)))()
        }
        "backup.tamanhos" => Ok(backup::tamanhos()),
        "backup.fazer" => (|| {
            backup::fazer_acompanhando(texto(a, "destino")?, &lista_de_textos(a, "partes"), avisar)
        })(),
        "backup.em_andamento" => Ok(json!(backup::em_andamento())),
        "backup.automatico_situacao" => crate::backup_auto::situacao(),
        "backup.automatico_salvar" => (|| {
            let cfg: crate::backup_auto::Config = serde_json::from_value(
                a.get("config").cloned().unwrap_or(Value::Null),
            )?;
            crate::backup_auto::salvar(cfg)
        })(),
        "backup.automatico" => crate::backup_auto::executar(logico(a, "agora_mesmo"), avisar),
        "backup.examinar" => {
            (|| backup::examinar(texto(a, "origem")?, texto_ou(a, "senha_mestra", "")))()
        }
        "backup.restaurar" => (|| {
            Ok(json!(backup::restaurar(
                texto(a, "origem")?,
                &lista_de_textos(a, "partes"),
                texto_ou(a, "senha_mestra", "")
            )?))
        })(),

        // ---- prestador ------------------------------------------------------------------ //
        "cadastro.delete_prestador" => (|| {
            cadastro::delete_prestador(texto(a, "documento")?)?;
            Ok(Value::Null)
        })(),

        _ => return None,
    })
}
