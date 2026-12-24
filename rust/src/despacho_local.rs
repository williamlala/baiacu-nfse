//! Operações que não tocam banco, arquivo, rede nem Windows: o mesmo código responde no Baiacu
//! do Windows, no servidor e, compilado em WebAssembly, no Baiacu pelo navegador (`wasm.rs`).
//! `despacho::executar` passa por aqui depois de conferir as permissões, como antes.
use serde_json::{Value, json};

use crate::argumentos::{inteiro, js, lista_de_textos, logico, numero, pares, texto, texto_ou};
use crate::erro::{Erro, Res};
use crate::correio_puro::{self as correio, EmailSettings, Valores};
use crate::{aparencia, busca, catalogo, consulta_puro as consulta, email_delta, texto as tx};

/// Os métodos atendidos aqui (o navegador pergunta a lista ao carregar o núcleo).
pub const METODOS: &[&str] = &[
    "texto.only_digits",
    "texto.only_doc",
    "texto.only_chave",
    "texto.mascara_documento",
    "texto.limpar_descricao",
    "texto.descricao_problemas",
    "texto.format_documento",
    "texto.cpf_valido",
    "texto.cnpj_valido",
    "texto.documento_valido",
    "texto.norm_decimal",
    "texto.is_decimal",
    "texto.sort_nome",
    "texto.upper_text",
    "texto.lower_email",
    "texto.numero_endereco",
    "email_delta.html_para_delta",
    "email_delta.delta_inicial",
    "email_delta.delta_para_html",
    "email_delta.delta_json",
    "email_delta.elementos_nao_suportados",
    "email_delta.mesmo_documento",
    "email_delta.html_com_padrao",
    "texto.fmt_money_br",
    "aparencia.validar",
    "aparencia.normalizar",
    "aparencia.hsv",
    "aparencia.de_hsv",
    "aparencia.escurecer",
    "aparencia.superficies",
    "aparencia.temas",
    "aparencia.limites",
    "busca.rotulo",
    "busca.numero_exato",
    "busca.casa",
    "cadastro.escolher_prestador_inicial",
    "cadastro.calcular_vencimento",
    "catalogo.preload",
    "catalogo.indop_options",
    "catalogo.cst_options",
    "catalogo.compatibilidade",
    "catalogo.avisos_correlacao",
    "catalogo.explicacao_ibs_cbs",
    "catalogo.usar_tabelas_do_servidor",
    "catalogo.recarregar",
    "catalogo.class_options",
    "catalogo.tribnac_options",
    "catalogo.nbs_options",
    "catalogo.valid_indop",
    "catalogo.valid_tribnac",
    "catalogo.valid_nbs",
    "catalogo.valid_classification",
    "cadastro.detalhes_de_cobranca",
    "consulta.url_nfse",
    "consulta.url_nfse_completa",
    "correio.padroes",
    "correio.validate",
    "correio.ativo_para",
    "correio.auto_para",
    "correio.classificar_erro",
    "correio.render",
    "correio.email_html",
    "correio.email_subject",
];

pub(crate) fn settings(a: &Value) -> Res<Option<EmailSettings>> {
    match a.get("settings") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(serde_json::from_value(v.clone())?)),
    }
}

fn valores(a: &Value) -> Valores {
    a.get("valores")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter_map(|p| {
                    Some((
                        p.get(0)?.as_str()?.to_string(),
                        p.get(1)?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn senha(a: &Value) -> Option<&str> {
    a.get("senha").and_then(Value::as_str)
}

pub fn despachar(metodo: &str, a: &Value) -> Option<Res<Value>> {
    Some(match metodo {
        // ---- texto ------------------------------------------------------------------ //
        "texto.only_digits" => texto(a, "valor").and_then(|v| js(tx::only_digits(v))),
        "texto.only_doc" => texto(a, "valor").and_then(|v| js(tx::only_doc(v))),
        "texto.only_chave" => texto(a, "valor").and_then(|v| js(tx::only_chave(v))),
        "texto.mascara_documento" => texto(a, "valor")
            .and_then(|v| js(tx::mascara_documento(v, texto_ou(a, "tipo_doc", "CNPJ")))),
        "texto.limpar_descricao" => texto(a, "valor").and_then(|v| js(tx::limpar_descricao(v))),
        "texto.descricao_problemas" => {
            texto(a, "valor").and_then(|v| js(tx::descricao_problemas(v)))
        }
        "texto.format_documento" => texto(a, "valor").and_then(|v| js(tx::format_documento(v))),
        "texto.cpf_valido" => texto(a, "valor").and_then(|v| js(tx::cpf_valido(v))),
        "texto.cnpj_valido" => texto(a, "valor").and_then(|v| js(tx::cnpj_valido(v))),
        "texto.documento_valido" => {
            texto(a, "valor").and_then(|v| js(tx::documento_valido(v, texto_ou(a, "tipo_doc", ""))))
        }
        "texto.norm_decimal" => texto(a, "valor").and_then(|v| js(tx::norm_decimal(v))),
        "texto.is_decimal" => texto(a, "valor").and_then(|v| js(tx::is_decimal(v))),
        "texto.sort_nome" => texto(a, "valor").and_then(|v| js(tx::sort_nome(v))),
        "texto.upper_text" => texto(a, "valor").and_then(|v| js(tx::upper_text(v))),
        "texto.lower_email" => texto(a, "valor").and_then(|v| js(tx::lower_email(v))),
        "texto.numero_endereco" => texto(a, "valor").and_then(|v| js(tx::numero_endereco(v))),
        // ---- editor de texto rico ---------------------------------------------------------- //
        "email_delta.html_para_delta" => Ok(Value::Array(email_delta::html_para_delta(texto_ou(
            a, "html", "",
        )))),
        "email_delta.delta_inicial" => js(email_delta::delta_json(&email_delta::html_para_delta(
            texto_ou(a, "html", ""),
        ))),
        "email_delta.delta_para_html" => js(email_delta::delta_para_html(
            a.get("delta").unwrap_or(&Value::Null),
        )),
        "email_delta.delta_json" => js(email_delta::delta_json(
            a.get("ops")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]),
        )),
        "email_delta.elementos_nao_suportados" => js(email_delta::elementos_nao_suportados(
            texto_ou(a, "html", ""),
        )),
        "email_delta.mesmo_documento" => js(email_delta::mesmo_documento(
            a.get("a").unwrap_or(&Value::Null),
            a.get("b").unwrap_or(&Value::Null),
        )),
        "email_delta.html_com_padrao" => js(email_delta::html_com_padrao(texto_ou(a, "corpo", ""))),
        "texto.fmt_money_br" => js(tx::fmt_money_br(texto_ou(a, "valor", ""))),
        // ---- aparência (as cores salvas ficam onde o programa roda) --------------------- //
        "aparencia.validar" => (|| Ok(json!(aparencia::validar(texto(a, "cor")?)?)))(),
        "aparencia.normalizar" => (|| Ok(json!(aparencia::normalizar(texto(a, "cor")?)?)))(),
        "aparencia.hsv" => (|| {
            let (h, s, v) = aparencia::hsv(texto(a, "cor")?)?;
            Ok(json!([h, s, v]))
        })(),
        "aparencia.de_hsv" => Ok(json!(aparencia::de_hsv(
            numero(a, "matiz", 0.0),
            numero(a, "intensidade", 0.0),
            numero(a, "claridade", 0.0)
        ))),
        "aparencia.escurecer" => (|| {
            Ok(json!(aparencia::escurecer(
                texto(a, "cor")?,
                numero(a, "fator", 1.0)
            )?))
        })(),
        "aparencia.superficies" => {
            (|| aparencia::superficies(texto(a, "fundo")?, texto(a, "cartoes")?))()
        }
        "aparencia.temas" => Ok(json!(
            aparencia::temas()
                .into_iter()
                .map(|(n, f, c)| json!([n, f, c]))
                .collect::<Vec<_>>()
        )),
        "aparencia.limites" => Ok(json!({
            "nativo": { "fundo": aparencia::NATIVO.0, "cartoes": aparencia::NATIVO.1 },
            "padrao": { "fundo": aparencia::PADRAO.0, "cartoes": aparencia::PADRAO.1 },
            "intensidade_max": aparencia::INTENSIDADE_MAX,
            "claridade_min": aparencia::CLARIDADE_MIN,
            "controle_intensidade_max": aparencia::CONTROLE_INTENSIDADE_MAX,
            "controle_claridade_min": aparencia::CONTROLE_CLARIDADE_MIN,
        })),
        // ---- busca --------------------------------------------------------------------- //
        "busca.rotulo" => js(busca::ROTULO),
        "busca.numero_exato" => js(busca::numero_exato(texto_ou(a, "consulta", ""))),
        "busca.casa" => js(busca::casa(
            texto_ou(a, "consulta", ""),
            texto_ou(a, "texto", ""),
            texto_ou(a, "chave", ""),
        )),
        // ---- catálogos (tabelas que vieram com o programa ou do servidor) ---------------------------------------------------------------- //
        "catalogo.preload" => {
            catalogo::preload();
            Ok(Value::Null)
        }
        // Consultas das tabelas com versão: `ambiente` ("1" produção, "2" homologação) e
        // `data` (AAAA-MM-DD; vazio = hoje) escolhem a tabela vigente.
        "catalogo.indop_options" => Ok(pares(&catalogo::indop_options(texto_ou(a, "ambiente", "1"), texto_ou(a, "data", "")))),
        "catalogo.cst_options" => Ok(pares(&catalogo::cst_options(texto_ou(a, "ambiente", "1"), texto_ou(a, "data", "")))),
        "catalogo.compatibilidade" => Ok(catalogo::compatibilidade(
            texto_ou(a, "ambiente", "1"),
            texto_ou(a, "data", ""),
            texto(a, "nbs").unwrap_or(""),
            texto(a, "trib_nac").unwrap_or(""),
        )),
        "catalogo.avisos_correlacao" => {
            let (amb, data) = (texto_ou(a, "ambiente", "1"), texto_ou(a, "data", ""));
            let mut avisos = catalogo::avisos_tabelas(
                amb,
                data,
                texto_ou(a, "indop", ""),
                texto_ou(a, "cst", ""),
                texto_ou(a, "cclasstrib", ""),
            );
            avisos.extend(catalogo::avisos_correlacao(
                amb,
                data,
                texto(a, "trib_nac").unwrap_or(""),
                texto(a, "nbs").unwrap_or(""),
                texto(a, "indop").unwrap_or(""),
                texto(a, "cclasstrib").unwrap_or(""),
            ));
            js(avisos)
        }
        // O que a classificação faz com as alíquotas do IBS e da CBS ("Redução de 70%…").
        "catalogo.explicacao_ibs_cbs" => Ok(Value::String(crate::reforma::explicacao(texto_ou(a, "cclasstrib", "")))),
        "catalogo.usar_tabelas_do_servidor" => catalogo::usar_tabelas_do_servidor(a.get("dados").unwrap_or(&Value::Null)),
        "catalogo.recarregar" => {
            catalogo::recarregar();
            Ok(Value::Null)
        }
        "catalogo.class_options" => texto(a, "cst")
            .map(|c| pares(&catalogo::class_options(texto_ou(a, "ambiente", "1"), texto_ou(a, "data", ""), c))),
        "catalogo.tribnac_options" => Ok(pares(catalogo::tribnac_options())),
        "catalogo.nbs_options" => Ok(pares(catalogo::nbs_options())),
        "catalogo.valid_indop" => texto(a, "codigo")
            .and_then(|c| js(catalogo::valid_indop(texto_ou(a, "ambiente", "1"), texto_ou(a, "data", ""), c))),
        "catalogo.valid_tribnac" => texto(a, "codigo").and_then(|c| js(catalogo::valid_tribnac(c))),
        "catalogo.valid_nbs" => texto(a, "codigo").and_then(|c| js(catalogo::valid_nbs(c))),
        "catalogo.valid_classification" => (|| {
            js(catalogo::valid_classification(
                texto_ou(a, "ambiente", "1"),
                texto_ou(a, "data", ""),
                texto(a, "cst")?,
                texto(a, "codigo")?,
            ))
        })(),
        // ---- cadastro ------------------------------------------------------------------ //
        "cadastro.escolher_prestador_inicial" => js(crate::cadastro_puro::escolher_prestador_inicial(
            &lista_de_textos(a, "disponiveis"),
            texto_ou(a, "preferido", ""),
        )),
        "cadastro.calcular_vencimento" => (|| {
            let referencia = tx::parse_iso_date(texto(a, "referencia")?)
                .ok_or_else(|| Erro::valor("Data de referência inválida."))?;
            let dia =
                u32::try_from(inteiro(a, "dia")?).map_err(|_| Erro::valor("Dia inválido."))?;
            let meses =
                u32::try_from(inteiro(a, "meses")?).map_err(|_| Erro::valor("Mês inválido."))?;
            js(crate::vencimento::calcular(referencia, dia, meses)?
                .format("%Y-%m-%d")
                .to_string())
        })(),

        "cadastro.detalhes_de_cobranca" => Ok(crate::cadastro_puro::detalhes_de_cobranca()),        // ---- consulta pública ----------------------------------------------------------- //
        "consulta.url_nfse" => Ok(json!(consulta::url_consulta_nfse(texto_ou(
            a, "ambiente", ""
        )))),
        "consulta.url_nfse_completa" => (|| {
            Ok(json!(consulta::url_consulta_nfse_completa(
                texto(a, "chave")?,
                texto_ou(a, "ambiente", "")
            )))
        })(),
        // ---- e-mail (configuração e modelos; o envio fica no servidor) ----------------- //
        "correio.padroes" => Ok(json!({
            "assunto": correio::ASSUNTO_PADRAO, "mensagem": correio::MENSAGEM_PADRAO,
            "fonte_padrao": email_delta::FONTE_PADRAO, "tamanho_padrao": email_delta::TAMANHO_PADRAO as i64,
        })),
        "correio.validate" => (|| js(settings(a)?.unwrap_or_default().validate(senha(a))))(),
        "correio.ativo_para" => (|| {
            js(settings(a)?
                .unwrap_or_default()
                .ativo_para(texto_ou(a, "ambiente", "")))
        })(),
        "correio.auto_para" => (|| {
            js(settings(a)?
                .unwrap_or_default()
                .auto_para(texto_ou(a, "ambiente", "")))
        })(),
        "correio.classificar_erro" => {
            let (categoria, msg) = correio::classificar_erro(
                texto_ou(a, "tipo", ""),
                texto_ou(a, "msg", ""),
                a.get("dados").unwrap_or(&Value::Null),
            );
            Ok(json!([categoria, msg]))
        }
        "correio.render" => js(correio::render_template(
            texto_ou(a, "modelo", ""),
            &valores(a),
            logico(a, "html"),
        )),
        "correio.email_html" => js(correio::email_html(texto_ou(a, "modelo", ""), &valores(a))),
        "correio.email_subject" => js(correio::email_subject(
            texto_ou(a, "modelo", ""),
            &valores(a),
        )),

        _ => return None,
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn cada_metodo_da_lista_e_atendido() {
        for m in METODOS {
            assert!(despachar(m, &json!({})).is_some(), "{m} está na lista e não é atendido");
        }
        assert!(despachar("cadastro.list_prestadores", &json!({})).is_none());
    }
}
