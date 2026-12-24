//! Notícias da NFS-e: as últimas publicações oficiais do portal gov.br/nfse, para o botão
//! "Notícias" do topo.
//!
//! Duas fontes, da API pública do próprio portal (Plone), a mesma que as páginas dele consultam:
//! - notícias (`portal_type=News Item`): avisos do Comitê Gestor, cronogramas;
//! - documentos (`portal_type=File`): Notas Técnicas, anexos de leiaute e pacotes XSD novos.
//!
//! Até 18/12/2026 a lista vinha do RSS (`search_rss`) e o texto, do HTML da página. Nesse dia o
//! portal trocou de plataforma: o RSS passou a responder 404 e o HTML das páginas vem sem o texto.
//!
//! Só lê: nada é gravado aqui (o que já foi visto fica nas preferências, pela tela). Roda no
//! processo da tela, inclusive no modo cliente: cada computador consulta o portal por conta
//! própria, e o servidor não participa.
//!
//! Segurança: só HTTPS, com a validação normal do certificado, e só www.gov.br; o endereço final
//! (depois de redirecionamentos) é conferido; cada resposta tem limite de tamanho; só ficam os
//! itens cujo link é uma página de gov.br/nfse (a tela abre esse link no navegador).
use serde_json::{Value, json};

use crate::erro::{Erro, Res};
use crate::rede::Sessao;

/// Raiz da API do portal: o endereço público da página, com `++api++` depois de `/nfse/`.
const PREFIXO_API: &str = "https://www.gov.br/nfse/++api++/";
const BUSCA_NOTICIAS: &str = "portal_type=News%20Item&b_size=25";
/// Mais itens que nas notícias: boa parte dos documentos é da NFS-e Via ou dos municípios.
const BUSCA_DOCUMENTOS: &str = "portal_type=File&b_size=50";
/// Página de notícias do portal (o "Ver todas" da tela).
pub const PAGINA_NOTICIAS: &str = "https://www.gov.br/nfse/pt-br/noticias";
const PREFIXO_LINK: &str = "https://www.gov.br/nfse/";
/// As respostas têm ~60 KB; o limite só barra uma resposta que não é a esperada.
const LIMITE: u64 = 2 << 20;
/// Itens devolvidos à tela (somando as duas fontes).
const MAXIMO: usize = 20;

/// Uma publicação do portal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Noticia {
    pub titulo: String,
    pub link: String,
    /// `AAAA-MM-DDTHH:MM`, no horário de Brasília (como o portal publica).
    pub data: String,
    /// "noticia" ou "documento".
    pub tipo: &'static str,
}

impl Noticia {
    fn json(&self) -> Value {
        json!({ "titulo": self.titulo, "link": self.link, "data": self.data, "tipo": self.tipo })
    }
}

/// "2026-12-09T01:45:36+00:00" → "2026-12-08T22:45" (o portal responde em UTC e mostra em Brasília).
fn data_do_portal(texto: &str) -> Option<String> {
    let brasilia = chrono::FixedOffset::west_opt(3 * 3600)?;
    let data = chrono::DateTime::parse_from_rfc3339(texto.trim()).ok()?;
    Some(data.with_timezone(&brasilia).format("%Y-%m-%dT%H:%M").to_string())
}

/// Tira espaços repetidos e quebras de linha de um título.
fn limpar(texto: &str) -> String {
    texto.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Título de documento mais legível: o portal usa o nome do arquivo ("ANEXO_I-SEFIN_ADN-DPS…",
/// "manual.pdf"); tira a extensão e troca "_" por espaço.
fn titulo_de_documento(titulo: &str) -> String {
    let mut t = titulo.trim();
    for ext in [".pdf", ".zip", ".xlsx", ".xls", ".xsd", ".docx"] {
        if t.len() > ext.len() && t.to_lowercase().ends_with(ext) {
            t = &t[..t.len() - ext.len()];
            break;
        }
    }
    limpar(&t.replace('_', " "))
}

/// Publicação sobre a NFS-e Via (concessionárias), que não interessa a quem emite.
fn sobre_nfse_via(titulo: &str, link: &str) -> bool {
    link.to_lowercase().contains("/nfs-e-via/") || titulo.to_lowercase().contains("nfs-e via")
}

/// Documento que não interessa a quem emite: material da NFS-e Via (concessionárias) e dos
/// municípios, e imagens soltas das notícias.
fn documento_fora_do_assunto(titulo: &str, link: &str) -> bool {
    let t = titulo.to_lowercase();
    let l = link.to_lowercase();
    l.contains("/nfs-e-via/")
        || t.contains("nfs-e via")
        || t.contains("concession")
        || t.contains("munic")
        || [".jpg", ".jpeg", ".png", ".gif", ".webp"].iter().any(|e| t.ends_with(e))
}

/// Os itens de uma busca da API do portal (`@search`).
pub fn itens_da_busca(corpo: &[u8], tipo: &'static str) -> Res<Vec<Noticia>> {
    let resposta: Value = serde_json::from_slice(corpo).map_err(|_| formato_inesperado())?;
    let lista = resposta.get("items").and_then(Value::as_array).ok_or_else(formato_inesperado)?;
    let campo = |item: &Value, nome: &str| item.get(nome).and_then(Value::as_str).map(limpar).unwrap_or_default();
    let mut itens = Vec::new();
    for item in lista {
        let titulo = campo(item, "title");
        let link = campo(item, "@id");
        let Some(data) = data_do_portal(&campo(item, "effective")) else { continue };
        if titulo.is_empty() || !link.starts_with(PREFIXO_LINK) || link.contains(char::is_whitespace) {
            continue;
        }
        if sobre_nfse_via(&titulo, &link) || (tipo == "documento" && documento_fora_do_assunto(&titulo, &link)) {
            continue;
        }
        let titulo = if tipo == "documento" { titulo_de_documento(&titulo) } else { titulo };
        itens.push(Noticia { titulo, link, data, tipo });
    }
    Ok(itens)
}

fn formato_inesperado() -> Erro {
    Erro::valor("O portal da NFS-e respondeu num formato inesperado.")
}

/// Junta as fontes: mais nova primeiro, sem repetir link, no máximo [MAXIMO].
pub fn juntar(mut itens: Vec<Noticia>) -> Vec<Noticia> {
    itens.sort_by(|a, b| b.data.cmp(&a.data).then_with(|| a.titulo.cmp(&b.titulo)));
    let mut vistos = std::collections::BTreeSet::new();
    itens.retain(|n| vistos.insert(n.link.clone()));
    itens.truncate(MAXIMO);
    itens
}

/// GET na API do portal; confere o endereço final e a situação.
fn consultar(s: &Sessao, url: &str, limite: u64) -> Res<Vec<u8>> {
    let r = s.get_ate(url, &[("Accept", "application/json")], limite)?;
    if !r.url.starts_with("https://www.gov.br/") {
        return Err(Erro::valor("O portal da NFS-e redirecionou para outro endereço."));
    }
    if r.status != 200 {
        return Err(Erro::valor(format!("O portal da NFS-e respondeu {}.", r.status)));
    }
    Ok(r.corpo)
}

/// `noticias.buscar`: as últimas publicações. Se só uma das fontes falhar, devolve a outra
/// com um aviso; se as duas falharem, é erro.
pub fn buscar() -> Res<Value> {
    let s = Sessao::nova(None, crate::rede::Tempo { conectar: 10.0, ler: 20.0 }, "Baiacu-NFS-e (noticias)", false)?;
    let mut itens = Vec::new();
    let mut falhas = Vec::new();
    for (busca, tipo) in [(BUSCA_NOTICIAS, "noticia"), (BUSCA_DOCUMENTOS, "documento")] {
        let url = format!("{PREFIXO_API}pt-br/@search?{busca}&sort_on=effective&sort_order=reverse&metadata_fields=effective");
        match consultar(&s, &url, LIMITE).and_then(|corpo| itens_da_busca(&corpo, tipo)) {
            Ok(mut lidos) => itens.append(&mut lidos),
            Err(e) => {
                // O endereço vai junto: foi ele que mudou em 18/12/2026.
                crate::registro::aviso("noticias", &format!("falha ao consultar o portal: {e} ({url})"));
                falhas.push(e);
            }
        }
    }
    if falhas.len() == 2 {
        return Err(falhas.remove(0));
    }
    let itens = juntar(itens);
    crate::registro::registrar(
        "noticias",
        crate::registro::Nivel::Debug,
        &format!("{} publicações lidas do portal", itens.len()),
    );
    Ok(json!({
        "itens": itens.iter().map(Noticia::json).collect::<Vec<_>>(),
        "pagina": PAGINA_NOTICIAS,
        "aviso": falhas.first().map(|e| format!("Parte das publicações não carregou: {e}")),
    }))
}

// ------------------------------------------------------------------------------------------- //
// Leitura de uma notícia (prévia e janela "ler a notícia")
// ------------------------------------------------------------------------------------------- //

/// Uma notícia tem ~30 KB na API.
const LIMITE_NOTICIA: u64 = 4 << 20;
const MAX_BLOCOS: usize = 300;
const MAX_TEXTO: usize = 60_000;

/// Um pedaço de texto de um bloco: negrito e, se for link, o endereço (só http/https).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trecho {
    pub texto: String,
    pub negrito: bool,
    pub link: Option<String>,
}

/// Um bloco da notícia: "p" (parágrafo), "li" (item de lista), "h" (intertítulo) ou "aviso"
/// (a caixa de destaque do portal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bloco {
    pub tipo: &'static str,
    pub trechos: Vec<Trecho>,
}

fn atributo(tag: &str, nome: &str) -> Option<String> {
    let baixo = tag.to_ascii_lowercase();
    let mut inicio = 0;
    while let Some(pos) = baixo[inicio..].find(nome) {
        let i = inicio + pos;
        inicio = i + nome.len();
        let antes = baixo[..i].chars().last();
        if !matches!(antes, Some(c) if c.is_whitespace()) {
            continue;
        }
        let resto = tag[i + nome.len()..].trim_start();
        let Some(resto) = resto.strip_prefix('=') else { continue };
        let resto = resto.trim_start();
        let (aspas, resto) = match resto.chars().next() {
            Some(c @ ('"' | '\'')) => (c, &resto[1..]),
            _ => return None,
        };
        let fim = resto.find(aspas)?;
        return Some(html_escape::decode_html_entities(&resto[..fim]).into_owned());
    }
    None
}

/// Endereço absoluto e seguro para abrir no navegador.
fn link_absoluto(href: &str) -> Option<String> {
    let h = href.trim();
    if h.starts_with("https://") || h.starts_with("http://") {
        return (!h.contains(char::is_whitespace)).then(|| h.to_string());
    }
    if h.starts_with('/') && !h.starts_with("//") {
        return Some(format!("https://www.gov.br{h}"));
    }
    None
}

/// O endereço de uma página do portal na API dele.
fn endereco_da_api(link: &str) -> Option<String> {
    let resto = link.strip_prefix(PREFIXO_LINK)?.split(['?', '#']).next()?.trim_end_matches('/');
    (!resto.is_empty() && !resto.starts_with("++")).then(|| format!("{PREFIXO_API}{resto}"))
}

/// O corpo de uma notícia em HTML simples, a partir dos blocos da API, para o leitor de HTML
/// abaixo. Aproveita o texto de qualquer bloco no formato do editor do portal ("slate"), os de
/// HTML e as tabelas; título, imagem, data e botões de compartilhar ficam de fora.
fn html_dos_blocos(pagina: &Value) -> String {
    fn texto(no: &Value, html: &mut String) {
        if let Some(t) = no.get("text").and_then(Value::as_str) {
            html.push_str(&html_escape::encode_text(t).replace('\n', "<br>"));
            return;
        }
        let filhos = no.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let tipo = no.get("type").and_then(Value::as_str).unwrap_or("");
        let (abre, fecha) = match tipo {
            "p" | "li" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "b" | "strong" => {
                (format!("<{tipo}>"), format!("</{tipo}>"))
            }
            "link" | "a" => {
                let url = no.pointer("/data/url").and_then(Value::as_str).unwrap_or("");
                (format!("<a href=\"{}\">", html_escape::encode_double_quoted_attribute(url)), "</a>".to_string())
            }
            _ => Default::default(),
        };
        html.push_str(&abre);
        filhos.iter().for_each(|f| texto(f, html));
        html.push_str(&fecha);
    }
    fn lista<'a>(v: &'a Value, campo: &str) -> &'a [Value] {
        v.get(campo).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
    }
    fn bloco(b: &Value, html: &mut String) {
        lista(b, "value").iter().for_each(|no| texto(no, html));
        if b.get("@type").and_then(Value::as_str) == Some("html") {
            html.push_str(b.get("html").and_then(Value::as_str).unwrap_or(""));
            html.push_str("<br>");
        }
        for linha in b.get("table").map(|t| lista(t, "rows")).unwrap_or_default() {
            html.push_str("<tr>");
            for celula in lista(linha, "cells") {
                html.push_str("<td>");
                // Só o conteúdo dos parágrafos: um <p> dentro da célula partiria a linha.
                lista(celula, "value").iter().flat_map(|no| lista(no, "children")).for_each(|no| texto(no, html));
            }
            html.push_str("</tr>");
        }
        // Blocos que guardam outros (colunas, sanfona).
        blocos(b, html);
        b.get("data").into_iter().for_each(|d| blocos(d, html));
    }
    fn blocos(v: &Value, html: &mut String) {
        let Some(todos) = v.get("blocks") else { return };
        for id in v.pointer("/blocks_layout/items").and_then(Value::as_array).into_iter().flatten() {
            if let Some(b) = id.as_str().and_then(|id| todos.get(id)) {
                bloco(b, html);
            }
        }
    }
    let mut html = String::new();
    blocos(pagina, &mut html);
    html
}

/// Transforma o HTML do corpo em blocos de texto. Só texto, negrito e links: nada do HTML é
/// exibido como HTML (scripts, estilos e imagens são descartados).
pub fn blocos_do_html(corpo: &str) -> Vec<Bloco> {
    struct Estado {
        blocos: Vec<Bloco>,
        atual: Vec<Trecho>,
        tipo: &'static str,
        negrito: usize,
        link: Option<String>,
        /// Níveis de `<div>` abertos e quais deles são a caixa de aviso.
        divs: Vec<bool>,
        total: usize,
    }
    impl Estado {
        fn em_aviso(&self) -> bool {
            self.divs.iter().any(|a| *a)
        }
        fn fechar(&mut self) {
            // Tira espaços das pontas do bloco.
            while self.atual.first().is_some_and(|t| t.texto.trim().is_empty()) {
                self.atual.remove(0);
            }
            while self.atual.last().is_some_and(|t| t.texto.trim().is_empty()) {
                self.atual.pop();
            }
            if let Some(t) = self.atual.first_mut() {
                t.texto = t.texto.trim_start().to_string();
            }
            if let Some(t) = self.atual.last_mut() {
                t.texto = t.texto.trim_end().to_string();
            }
            if !self.atual.is_empty() && self.blocos.len() < MAX_BLOCOS {
                let tipo = if self.em_aviso() { "aviso" } else { self.tipo };
                self.blocos.push(Bloco { tipo, trechos: std::mem::take(&mut self.atual) });
            }
            self.atual.clear();
            self.tipo = "p";
        }
        fn texto(&mut self, bruto: &str) {
            let t = html_escape::decode_html_entities(bruto);
            let mut limpo = String::with_capacity(t.len());
            let mut espaco = false;
            // Um espaço só, e nunca no começo do bloco. Vale também para o trecho que é só
            // espaço, entre um negrito e um link.
            let cabe_espaco = |limpo: &str, atual: &[Trecho]| {
                !limpo.is_empty() || atual.last().is_some_and(|x| !x.texto.ends_with(' '))
            };
            for c in t.chars() {
                if c.is_whitespace() {
                    espaco = true;
                } else {
                    if espaco && cabe_espaco(&limpo, &self.atual) {
                        limpo.push(' ');
                    }
                    espaco = false;
                    limpo.push(c);
                }
            }
            if espaco && cabe_espaco(&limpo, &self.atual) {
                limpo.push(' ');
            }
            if limpo.is_empty() || self.total >= MAX_TEXTO {
                return;
            }
            self.total += limpo.len();
            let negrito = self.negrito > 0;
            match self.atual.last_mut() {
                Some(u) if u.negrito == negrito && u.link == self.link => u.texto.push_str(&limpo),
                _ => self.atual.push(Trecho { texto: limpo, negrito, link: self.link.clone() }),
            }
        }
    }
    let mut e = Estado { blocos: Vec::new(), atual: Vec::new(), tipo: "p", negrito: 0, link: None, divs: Vec::new(), total: 0 };
    let mut i = 0;
    while i < corpo.len() {
        let Some(pos) = corpo[i..].find('<') else {
            e.texto(&corpo[i..]);
            break;
        };
        if pos > 0 {
            e.texto(&corpo[i..i + pos]);
        }
        let ini = i + pos;
        // Comentário.
        if corpo[ini..].starts_with("<!--") {
            i = corpo[ini..].find("-->").map_or(corpo.len(), |f| ini + f + 3);
            continue;
        }
        let Some(fim_rel) = corpo[ini..].find('>') else { break };
        let tag = &corpo[ini + 1..ini + fim_rel];
        i = ini + fim_rel + 1;
        let fecha = tag.starts_with('/');
        let nome: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match (nome.as_str(), fecha) {
            ("script" | "style", false) => {
                let fim = format!("</{nome}");
                i = corpo[i..].to_ascii_lowercase().find(&fim).map_or(corpo.len(), |f| i + f);
            }
            ("p" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "blockquote", false) => {
                e.fechar();
                e.tipo = match nome.as_str() {
                    "li" => "li",
                    n if n.starts_with('h') && n.len() == 2 => "h",
                    _ => "p",
                };
            }
            ("p" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "tr" | "blockquote" | "ul" | "ol" | "table", true) => e.fechar(),
            ("br", _) => e.fechar(),
            ("td" | "th", false) => {
                if !e.atual.is_empty() {
                    e.texto(" · ");
                }
            }
            ("div", false) => {
                e.fechar();
                let aviso = atributo(tag, "class").is_some_and(|c| c.split_whitespace().any(|x| x == "br-message"));
                e.divs.push(aviso);
            }
            ("div", true) => {
                e.fechar();
                e.divs.pop();
            }
            ("b" | "strong", false) => e.negrito += 1,
            ("b" | "strong", true) => e.negrito = e.negrito.saturating_sub(1),
            ("a", false) => e.link = atributo(tag, "href").and_then(|h| link_absoluto(&h)),
            ("a", true) => e.link = None,
            _ => {}
        }
    }
    e.fechar();
    // Uma caixa de aviso sem texto próprio não fica sozinha: blocos vazios já saíram.
    e.blocos
}

fn bloco_json(b: &Bloco) -> Value {
    json!({
        "tipo": b.tipo,
        "trechos": b.trechos.iter().map(|t| json!({"texto": t.texto, "negrito": t.negrito, "link": t.link})).collect::<Vec<_>>(),
    })
}

/// `noticias.ler`: o texto de uma notícia do portal, em blocos. Só aceita páginas de
/// www.gov.br/nfse.
pub fn ler(link: &str) -> Res<Value> {
    let Some(url) = endereco_da_api(link).filter(|u| !u.contains(char::is_whitespace)) else {
        return Err(Erro::valor("Endereço fora do portal da NFS-e recusado."));
    };
    let s = Sessao::nova(None, crate::rede::Tempo { conectar: 10.0, ler: 20.0 }, "Baiacu-NFS-e (noticias)", false)?;
    // Uma queda de conexão passageira não deixa a notícia sem texto: tenta mais uma vez.
    let corpo = consultar(&s, &url, LIMITE_NOTICIA).or_else(|e| {
        crate::registro::aviso("noticias", &format!("nova tentativa de ler a notícia: {e} ({url})"));
        consultar(&s, &url, LIMITE_NOTICIA)
    })?;
    let pagina: Value = serde_json::from_slice(&corpo).map_err(|_| formato_inesperado())?;
    let blocos = blocos_do_html(&html_dos_blocos(&pagina));
    if blocos.is_empty() {
        crate::registro::aviso("noticias", &format!("a notícia veio sem texto ({url})"));
    }
    Ok(json!({
        "link": link,
        "descricao": limpar(pagina.get("description").and_then(Value::as_str).unwrap_or("")),
        "blocos": blocos.iter().map(bloco_json).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod testes {
    use super::*;

    const BUSCA: &str = r#"{"@id": "https://www.gov.br/nfse/pt-br/@search", "items_total": 7, "items": [
  {"@id": "https://www.gov.br/nfse/pt-br/noticias/a", "@type": "News Item", "title": "Releases 1, 2 e 3 da Nota Técnica 009\n entram em produção", "effective": "2026-12-04T21:13:00+00:00"},
  {"@id": "https://mal.com/x", "title": "Fora", "effective": "2026-12-05T13:00:00+00:00"},
  {"@id": "https://www.gov.br/nfse/y", "title": "Sem data", "effective": null},
  {"@id": "https://www.gov.br/nfse/pt-br/z.zip", "title": "Esquemas XSD Produção Restrita 20261208", "effective": "2026-12-08T18:42:48+00:00"},
  {"@id": "https://www.gov.br/nfse/pt-br/nfs-e-via/doc/v.pdf", "title": "Guia NFS-e Via", "effective": "2026-12-03T23:23:35+00:00"},
  {"@id": "https://www.gov.br/nfse/pt-br/m.pdf", "title": "PROD-RES-manual-municípios-apis.pdf", "effective": "2026-11-25T18:42:50+00:00"},
  {"title": "Sem endereço", "effective": "2026-11-25T18:42:50+00:00"}
]}"#;

    #[test]
    fn le_a_busca_do_portal() {
        let n = itens_da_busca(BUSCA.as_bytes(), "noticia").unwrap();
        assert_eq!(n.len(), 3, "{n:?}");
        assert_eq!(n[0].titulo, "Releases 1, 2 e 3 da Nota Técnica 009 entram em produção");
        assert_eq!(n[0].data, "2026-12-04T18:13");
        assert!(n.iter().all(|i| i.link.starts_with(PREFIXO_LINK)));
        let d = itens_da_busca(BUSCA.as_bytes(), "documento").unwrap();
        assert_eq!(d.iter().map(|i| i.titulo.as_str()).collect::<Vec<_>>(), [
            "Releases 1, 2 e 3 da Nota Técnica 009 entram em produção",
            "Esquemas XSD Produção Restrita 20261208",
        ]);
        // A página do portal no lugar da API, ou a API com outro formato.
        assert!(itens_da_busca(b"<!doctype html>", "noticia").is_err());
        assert!(itens_da_busca(b"{\"message\": \"x\"}", "noticia").is_err());
        assert!(itens_da_busca(b"{\"items\": []}", "noticia").unwrap().is_empty());
        assert_eq!(titulo_de_documento("ANEXO_I-SEFIN_ADN-DPS_NFSe-v1.02-20261208.xlsx"), "ANEXO I-SEFIN ADN-DPS NFSe-v1.02-20261208");
        assert_eq!(titulo_de_documento("Nota Técnica Nº 009 v1.02"), "Nota Técnica Nº 009 v1.02");
        assert_eq!(titulo_de_documento("manual.pdf"), "manual");
    }

    #[test]
    fn le_o_corpo_da_noticia() {
        let pagina: Value = serde_json::from_str(r#"{
  "blocks_layout": {"items": ["t", "i", "v", "p", "l", "h", "x", "q", "c", "sumiu"]},
  "blocks": {
    "q": {"@type": "slateTable", "table": {"rows": [{"cells": [
      {"type": "header", "value": [{"type": "p", "children": [{"text": "A"}]}]},
      {"type": "data", "value": [{"type": "p", "children": [{"type": "strong", "children": [{"text": "B"}]}]}]}]}]}},
    "t": {"@type": "title"},
    "i": {"@type": "image", "alt": "foto", "url": "x.png"},
    "v": {"@type": "slate", "value": [{"type": "p", "children": [{"text": "      "}]}]},
    "p": {"@type": "slate", "value": [{"type": "p", "children": [{"text": "A SE/CGNFS-e informa: 1 < 2 & a "}, {"type": "strong", "children": [{"text": "NT 009"}]},
      {"text": " avança. Veja "}, {"type": "link", "data": {"url": "/nfse/pt-br/noticias"}, "children": [{"text": ""}, {"type": "i", "children": [{"text": "aqui"}]}]}, {"text": "."}]}]},
    "l": {"@type": "slate", "value": [{"type": "ul", "children": [{"type": "li", "children": [{"text": "Item um"}]},
      {"type": "li", "children": [{"text": "Item "}, {"type": "link", "data": {"url": "javascript:alert(1)"}, "children": [{"text": "dois"}]}]}]}]},
    "h": {"@type": "slate", "value": [{"type": "h3", "children": [{"text": "Intertítulo"}]}, {"type": "p", "children": [{"text": "Linha 1\nLinha 2"}]}]},
    "x": {"@type": "html", "html": "<div class=\"br-message warning\"><p><b>Atualização:</b> adiada para 08/12.</p></div><script>x()</script><style>p{}</style>"},
    "c": {"@type": "gridBlock", "blocks_layout": {"items": ["c1"]}, "blocks": {"c1": {"@type": "slate", "value": [{"type": "p", "children": [{"text": " "}, {"type": "b", "children": [{"text": "Na "}]}, {"text": "\u00a0"}, {"type": "link", "data": {"url": "https://www.gov.br/x"}, "children": [{"text": " coluna"}]}, {"text": " "}]}]}}}
  }}"#).unwrap();
        let b = blocos_do_html(&html_dos_blocos(&pagina));
        let textos: Vec<(String, &str)> = b
            .iter()
            .map(|x| (x.trechos.iter().map(|t| t.texto.as_str()).collect::<String>(), x.tipo))
            .collect();
        assert_eq!(textos, vec![
            ("A SE/CGNFS-e informa: 1 < 2 & a NT 009 avança. Veja aqui.".to_string(), "p"),
            ("Item um".to_string(), "li"),
            ("Item dois".to_string(), "li"),
            ("Intertítulo".to_string(), "h"),
            ("Linha 1".to_string(), "p"),
            ("Linha 2".to_string(), "p"),
            ("Atualização: adiada para 08/12.".to_string(), "aviso"),
            ("A · B".to_string(), "p"),
            ("Na coluna".to_string(), "p"),
        ]);
        assert_eq!(b[0].trechos[1].texto, "NT 009");
        assert!(b[0].trechos[1].negrito);
        let link = b[0].trechos.iter().find(|t| t.link.is_some()).unwrap();
        assert_eq!(link.link.as_deref(), Some("https://www.gov.br/nfse/pt-br/noticias"));
        assert!(b[2].trechos.iter().all(|t| t.link.is_none()), "javascript: nunca vira link");
        assert!(b[6].trechos[0].negrito && b[6].trechos[0].texto == "Atualização:");
        assert!(html_dos_blocos(&json!({"title": "sem blocos"})).is_empty());
    }

    #[test]
    fn endereco_da_noticia_na_api() {
        let api = |l: &str| endereco_da_api(l);
        assert_eq!(api("https://www.gov.br/nfse/pt-br/noticias/a/").as_deref(), Some("https://www.gov.br/nfse/++api++/pt-br/noticias/a"));
        assert_eq!(api("https://www.gov.br/nfse/pt-br/noticias/a?x=1#y").as_deref(), Some("https://www.gov.br/nfse/++api++/pt-br/noticias/a"));
        for ruim in ["https://mal.com/x", "http://www.gov.br/nfse/a", "https://www.gov.br/nfse/", "https://www.gov.br/nfse/++api++/a", ""] {
            assert_eq!(api(ruim), None, "{ruim}");
            assert!(ler(ruim).is_err(), "{ruim}");
        }
    }

    #[test]
    fn datas_do_portal() {
        assert_eq!(data_do_portal("2026-12-08T18:42:48+00:00").as_deref(), Some("2026-12-08T15:42"));
        // Vira o dia: 01h45 em UTC ainda é a noite anterior em Brasília.
        assert_eq!(data_do_portal("2026-12-09T01:45:36+00:00").as_deref(), Some("2026-12-08T22:45"));
        assert_eq!(data_do_portal(" 2026-01-02T07:05:00-03:00 ").as_deref(), Some("2026-01-02T07:05"));
        for ruim in ["", "2026/12/08 15:42:48 GMT-3", "2026-12-08", "None"] {
            assert_eq!(data_do_portal(ruim), None, "{ruim}");
        }
    }

    #[test]
    fn junta_ordena_e_limita() {
        let n = |t: &str, d: &str, l: &str| Noticia {
            titulo: t.into(),
            link: format!("{PREFIXO_LINK}{l}"),
            data: d.into(),
            tipo: "noticia",
        };
        let mut v = vec![n("velha", "2026-01-01T00:00", "a"), n("nova", "2026-12-08T10:00", "b"), n("repetida", "2026-12-01T00:00", "b")];
        for i in 0..30 {
            v.push(n("x", "2025-01-01T00:00", &format!("x{i}")));
        }
        let j = juntar(v);
        assert_eq!(j.len(), MAXIMO);
        assert_eq!(j[0].titulo, "nova");
        assert_eq!(j[1].titulo, "velha");
        assert_eq!(j.iter().filter(|i| i.link.ends_with("/b")).count(), 1);
    }
}
