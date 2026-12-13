//! A parte do e-mail que não usa banco, rede nem arquivo: roda também no Baiacu pelo
//! navegador (núcleo em WebAssembly). O envio e a configuração gravada ficam em correio.rs.
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cadastro_puro::{AMBIENTE_HOMOLOGACAO, AMBIENTE_PRODUCAO};
use crate::email_delta;
use crate::texto::aparar;

/// Escopo de ambiente das opções de e-mail: "1" = só produção, "2" = só homologação, "ambos".
pub const ESCOPO_AMBOS: &str = "ambos";
pub(crate) const ESCOPOS: [&str; 3] = [AMBIENTE_PRODUCAO, AMBIENTE_HOMOLOGACAO, ESCOPO_AMBOS];
const SEGURANCAS: [&str; 3] = ["starttls", "ssl", "none"];

pub const ASSUNTO_PADRAO: &str = "NFS-e {numero} - {prestador}";
/// O corpo do e-mail é HTML PURO: quebras de linha são <br>, e qualquer tag (cor/fonte/negrito)
/// vale como escrita.
pub const MENSAGEM_PADRAO: &str = "Prezado cliente {tomador},<br><br>Segue em anexo a NFS-e número {numero}.<br>Chave de acesso: {chave}<br><br>\
Consulte a autenticidade em: {url_consulta}<br><br>Atenciosamente,<br>{prestador}<br><br>\
<i style=\"font-style:italic;font-size:12px;color:#c62828\">**Este é um e-mail automático, favor não responder**</i>";

fn escopo_atende(escopo: &str, ambiente: &str) -> bool {
    let e = aparar(if escopo.is_empty() {
        ESCOPO_AMBOS
    } else {
        escopo
    })
    .to_lowercase();
    let e = if ESCOPOS.contains(&e.as_str()) {
        e
    } else {
        ESCOPO_AMBOS.to_string()
    };
    e == ESCOPO_AMBOS || e == aparar(ambiente)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EmailSettings {
    pub ativo: bool,
    /// "1" | "2" | "ambos" — onde o envio vale.
    pub ativo_ambientes: String,
    pub auto_enviar: bool,
    /// "1" | "2" | "ambos" — onde o envio automático vale.
    pub auto_ambientes: String,
    pub smtp_host: String,
    pub smtp_port: String,
    /// starttls, ssl ou none.
    pub seguranca: String,
    pub usuario: String,
    pub remetente: String,
    pub nome_remetente: String,
    pub assunto: String,
    pub mensagem: String,
    pub senha_configurada: bool,
}

impl Default for EmailSettings {
    fn default() -> Self {
        EmailSettings {
            ativo: false,
            ativo_ambientes: ESCOPO_AMBOS.into(),
            auto_enviar: false,
            auto_ambientes: ESCOPO_AMBOS.into(),
            smtp_host: String::new(),
            smtp_port: "587".into(),
            seguranca: "starttls".into(),
            usuario: String::new(),
            remetente: String::new(),
            nome_remetente: String::new(),
            assunto: ASSUNTO_PADRAO.into(),
            mensagem: MENSAGEM_PADRAO.into(),
            senha_configurada: false,
        }
    }
}

impl EmailSettings {
    /// Envio (manual ou automático) habilitado para o ambiente da nota?
    pub fn ativo_para(&self, ambiente: &str) -> bool {
        self.ativo && escopo_atende(&self.ativo_ambientes, ambiente)
    }

    /// Envio AUTOMÁTICO pós-emissão habilitado para o ambiente da nota?
    pub fn auto_para(&self, ambiente: &str) -> bool {
        self.ativo_para(ambiente)
            && self.auto_enviar
            && escopo_atende(&self.auto_ambientes, ambiente)
    }

    pub fn validate(&self, senha: Option<&str>) -> Vec<String> {
        let mut erros = Vec::new();
        if !self.ativo {
            return erros;
        }
        if aparar(&self.smtp_host).is_empty() {
            erros.push("Servidor SMTP é obrigatório.".to_string());
        }
        if !aparar(&self.smtp_port)
            .parse::<i64>()
            .is_ok_and(|p| (1..=65535).contains(&p))
        {
            erros.push("Porta SMTP deve ser um número entre 1 e 65535.".to_string());
        }
        if !SEGURANCAS.contains(&self.seguranca.to_lowercase().as_str()) {
            erros.push("Segurança deve ser STARTTLS, SSL ou Nenhuma.".to_string());
        }
        let remetente = if self.remetente.is_empty() {
            &self.usuario
        } else {
            &self.remetente
        };
        if !aparar(remetente).contains('@') {
            erros.push("Informe um e-mail remetente válido.".to_string());
        }
        if !aparar(&self.usuario).is_empty()
            && !(senha.is_some_and(|s| !s.is_empty()) || self.senha_configurada)
        {
            erros.push("Informe a senha/app password do SMTP.".to_string());
        }
        erros
    }
}

// --------------------------------------------------------------------------------------------- //
// Modelo da mensagem
// --------------------------------------------------------------------------------------------- //
pub type Valores = Vec<(String, String)>;

fn rx_variavel() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\{\{|\}\}|\{([a-z_][a-z0-9_]*)\}").expect("expressão regular"))
}

/// Substitui as {variáveis} do assunto/mensagem. {nome} conhecido vira o valor; {nome}
/// desconhecido fica como escrito (o usuário enxerga o erro de digitação no e-mail de teste);
/// "{{"/"}}" valem "{"/"}"; qualquer outra chave fica literal. Com `html`, o valor é escapado —
/// um tomador "A <B> LTDA" não pode virar tag no corpo.
pub fn render_template(modelo: &str, valores: &Valores, html: bool) -> String {
    rx_variavel()
        .replace_all(modelo, |m: &regex::Captures| {
            let ficha = &m[0];
            if ficha == "{{" {
                return "{".to_string();
            }
            if ficha == "}}" {
                return "}".to_string();
            }
            match valores.iter().find(|(k, _)| k == &m[1]) {
                None => ficha.to_string(),
                Some((_, v)) if html => v
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;"),
                Some((_, v)) => v.clone(),
            }
        })
        .into_owned()
}

/// A mensagem como HTML PURO, fiel ao que o usuário escreveu: as tags valem como digitadas. O
/// texto sem fonte/tamanho próprios sai na fonte padrão do editor.
pub fn email_html(modelo: &str, valores: &Valores) -> String {
    email_delta::html_com_padrao(&render_template(modelo, valores, true))
}

/// Assunto é texto puro: troca as variáveis e remove eventuais tags HTML.
pub fn email_subject(modelo: &str, valores: &Valores) -> String {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let r = TAG.get_or_init(|| Regex::new(r"<[^>]+>").expect("expressão regular"));
    aparar(&r.replace_all(&render_template(modelo, valores, false), "")).to_string()
}

/// (categoria, mensagem para o usuário). Categorias:
///   'cota'       — limite diário/taxa do Gmail estourado (550 5.4.5 / 550 5.7.1): NÃO adianta
///                  reenviar hoje; o bloqueio dura de 1 a 24 h.
///   'senha'      — 535: a senha de APP foi revogada. Não é caso de nova tentativa.
///   'temporario' — 4.x.x: nova tentativa mais tarde.
///   'outro'      — o resto.
pub fn classificar_erro(tipo: &str, msg: &str, dados: &Value) -> (&'static str, String) {
    if tipo == "SMTPAuthenticationError" {
        return (
            "senha",
            "O servidor recusou a autenticação. Se você trocou a senha da conta Google, a senha de app foi revogada — gere outra e \
             reconfigure na aba E-mail."
                .to_string(),
        );
    }
    let texto = dados
        .get("smtp_error")
        .and_then(Value::as_str)
        .unwrap_or("");
    if texto.contains("5.4.5")
        || texto.contains("5.7.1")
        || texto.to_lowercase().contains("sending limit")
    {
        return (
            "cota",
            "Limite diário de envio do provedor estourado (Gmail gratuito: 500/dia). O bloqueio dura de 1 a 24 horas — os próximos \
             envios vão falhar até lá."
                .to_string(),
        );
    }
    if let Some(codigo) = dados
        .get("smtp_code")
        .and_then(Value::as_i64)
        .filter(|c| (400..500).contains(c))
    {
        return (
            "temporario",
            format!(
                "Falha temporária do servidor de e-mail ({codigo}). Vale tentar de novo em alguns minutos."
            ),
        );
    }
    ("outro", msg.to_string())
}
