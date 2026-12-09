//! Notícias da NFS-e: as últimas publicações oficiais do portal gov.br/nfse, para o botão
//! "Notícias" do topo.
//!
//! Duas fontes, os feeds RSS do próprio portal (Plone):
//! - notícias (`portal_type=collective.nitf.content`): avisos do Comitê Gestor, cronogramas;
//! - documentos (`portal_type=File`): Notas Técnicas, anexos de leiaute e pacotes XSD novos.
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

const BASE: &str = "https://www.gov.br/nfse/pt-br/search_rss";
const FEED_NOTICIAS: &str = "portal_type=collective.nitf.content&sort_on=effective&sort_order=reverse";
const FEED_DOCUMENTOS: &str = "portal_type=File&sort_on=effective&sort_order=reverse";
/// Página de notícias do portal (o "Ver todas" da tela).
pub const PAGINA_NOTICIAS: &str = "https://www.gov.br/nfse/pt-br/noticias";
const PREFIXO_LINK: &str = "https://www.gov.br/nfse/";
/// Os feeds têm ~15 KB; o limite só barra uma resposta que não é a esperada.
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

/// "2026/12/04 18:13:00 GMT-3" → "2026-12-04T18:13".
fn data_do_feed(texto: &str) -> Option<String> {
    let t = texto.trim();
    let (dia, hora) = t.split_once(' ')?;
    let partes: Vec<&str> = dia.split('/').collect();
    let [a, m, d] = partes.as_slice() else { return None };
    let ok = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if !(ok(a, 4) && ok(m, 2) && ok(d, 2)) {
        return None;
    }
    let hm = hora.get(..5).filter(|h| {
        let b = h.as_bytes();
        b[2] == b':' && ok(&h[..2], 2) && ok(&h[3..], 2)
    })?;
    Some(format!("{a}-{m}-{d}T{hm}"))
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

/// Os itens de um feed RSS 1.0 (RDF) do portal.
pub fn itens_do_feed(xml: &str, tipo: &'static str) -> Res<Vec<Noticia>> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|_| Erro::valor("O portal da NFS-e respondeu num formato inesperado."))?;
    let filho = |no: roxmltree::Node, nome: &str| {
        no.children()
            .find(|c| c.is_element() && c.tag_name().name() == nome)
            .and_then(|c| c.text())
            .map(limpar)
            .unwrap_or_default()
    };
    let mut itens = Vec::new();
    for item in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "item") {
        let titulo = filho(item, "title");
        let link = filho(item, "link");
        let Some(data) = data_do_feed(&filho(item, "date")) else { continue };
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

/// Junta as fontes: mais nova primeiro, sem repetir link, no máximo [MAXIMO].
pub fn juntar(mut itens: Vec<Noticia>) -> Vec<Noticia> {
    itens.sort_by(|a, b| b.data.cmp(&a.data).then_with(|| a.titulo.cmp(&b.titulo)));
    let mut vistos = std::collections::BTreeSet::new();
    itens.retain(|n| vistos.insert(n.link.clone()));
    itens.truncate(MAXIMO);
    itens
}

fn baixar_feed(s: &Sessao, consulta: &str) -> Res<String> {
    let url = format!("{BASE}?{consulta}");
    let r = s.get_ate(&url, &[("Accept", "application/rss+xml, application/xml, text/xml")], LIMITE)?;
    if !r.url.starts_with("https://www.gov.br/") {
        return Err(Erro::valor("O portal da NFS-e redirecionou para outro endereço."));
    }
    if r.status != 200 {
        return Err(Erro::valor(format!("O portal da NFS-e respondeu {}.", r.status)));
    }
    Ok(String::from_utf8_lossy(&r.corpo).into_owned())
}

/// `noticias.buscar`: as últimas publicações. Se só uma das fontes falhar, devolve a outra
/// com um aviso; se as duas falharem, é erro.
pub fn buscar() -> Res<Value> {
    let s = Sessao::nova(None, crate::rede::Tempo { conectar: 10.0, ler: 20.0 }, "Baiacu-NFS-e (noticias)", false)?;
    let mut itens = Vec::new();
    let mut falhas = Vec::new();
    for (consulta, tipo) in [(FEED_NOTICIAS, "noticia"), (FEED_DOCUMENTOS, "documento")] {
        match baixar_feed(&s, consulta).and_then(|xml| itens_do_feed(&xml, tipo)) {
            Ok(mut lidos) => itens.append(&mut lidos),
            Err(e) => falhas.push(e),
        }
    }
    if falhas.len() == 2 {
        let e = falhas.remove(0);
        crate::registro::aviso("noticias", &format!("falha ao consultar o portal: {e}"));
        return Err(e);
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

/// A página de uma notícia tem ~100 KB.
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

/// O trecho HTML do corpo: do `<div ...rnews:articleBody...>` até o `</div>` que o fecha.
fn corpo_da_pagina(html: &str) -> Option<&str> {
    let marca = html.find("rnews:articleBody").or_else(|| html.find("id=\"parent-fieldname-text\""))?;
    let abre = html[..marca].rfind("<div")?;
    let inicio = html[abre..].find('>')? + abre + 1;
    let mut nivel = 1usize;
    let mut i = inicio;
    // Compara em bytes: depois de um "<" pode vir um caractere de vários bytes ("<“...").
    let bytes = html.as_bytes();
    while let Some(pos) = html[i..].find('<') {
        let j = i + pos;
        let resto = &bytes[j..];
        if resto.len() >= 4 && resto[..4].eq_ignore_ascii_case(b"<div") {
            nivel += 1;
        } else if resto.len() >= 5 && resto[..5].eq_ignore_ascii_case(b"</div") {
            nivel -= 1;
            if nivel == 0 {
                return Some(&html[inicio..j]);
            }
        }
        i = j + 1;
    }
    Some(&html[inicio..])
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
            for c in t.chars() {
                if c.is_whitespace() {
                    espaco = true;
                } else {
                    if espaco && (!limpo.is_empty() || self.atual.last().is_some_and(|x| !x.texto.ends_with(' '))) {
                        limpo.push(' ');
                    } else if espaco && limpo.is_empty() && !self.atual.is_empty() {
                        limpo.push(' ');
                    }
                    espaco = false;
                    limpo.push(c);
                }
            }
            if espaco && !limpo.is_empty() {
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

/// O resumo da página (`<p class="documentDescription">`), quando há.
fn descricao_da_pagina(html: &str) -> String {
    let Some(marca) = html.find("documentDescription") else { return String::new() };
    let Some(abre) = html[marca..].find('>') else { return String::new() };
    let inicio = marca + abre + 1;
    let Some(fim) = html[inicio..].find("</") else { return String::new() };
    let texto = html_escape::decode_html_entities(&html[inicio..inicio + fim]);
    limpar(&texto)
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
    if !link.starts_with(PREFIXO_LINK) || link.contains(char::is_whitespace) {
        return Err(Erro::valor("Endereço fora do portal da NFS-e recusado."));
    }
    let s = Sessao::nova(None, crate::rede::Tempo { conectar: 10.0, ler: 20.0 }, "Baiacu-NFS-e (noticias)", false)?;
    // Uma queda de conexão passageira não deixa a notícia sem texto: tenta mais uma vez.
    let r = match s.get_ate(link, &[("Accept", "text/html")], LIMITE_NOTICIA) {
        Ok(r) => r,
        Err(e) => {
            crate::registro::aviso("noticias", &format!("nova tentativa de ler a notícia: {e}"));
            s.get_ate(link, &[("Accept", "text/html")], LIMITE_NOTICIA)?
        }
    };
    if !r.url.starts_with("https://www.gov.br/") {
        return Err(Erro::valor("O portal da NFS-e redirecionou para outro endereço."));
    }
    if r.status != 200 {
        return Err(Erro::valor(format!("O portal da NFS-e respondeu {}.", r.status)));
    }
    let html = String::from_utf8_lossy(&r.corpo);
    let blocos = corpo_da_pagina(&html).map(blocos_do_html).unwrap_or_default();
    Ok(json!({
        "link": link,
        "descricao": descricao_da_pagina(&html),
        "blocos": blocos.iter().map(bloco_json).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod testes {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns="http://purl.org/rss/1.0/">
<channel rdf:about="https://www.gov.br/nfse/pt-br/search_rss"><title>Português (Brasil)</title></channel>
  <item rdf:about="https://www.gov.br/nfse/pt-br/noticias/a">
    <title>Releases 1, 2 e 3 da Nota Técnica 009
      entram em produção</title>
    <link>https://www.gov.br/nfse/pt-br/noticias/a</link>
    <description></description>
    <dc:date>2026/12/04 18:13:00 GMT-3</dc:date>
  </item>
  <item rdf:about="x"><title>Fora</title><link>https://mal.com/x</link><dc:date>2026/12/05 10:00:00 GMT-3</dc:date></item>
  <item rdf:about="y"><title>Sem data</title><link>https://www.gov.br/nfse/y</link></item>
  <item rdf:about="z"><title>Esquemas XSD Produção Restrita 20261208</title><link>https://www.gov.br/nfse/pt-br/z.zip/view</link><dc:date>2026/12/08 15:42:48 GMT-3</dc:date></item>
  <item rdf:about="v"><title>Guia NFS-e Via</title><link>https://www.gov.br/nfse/pt-br/nfs-e-via/doc/v.pdf/view</link><dc:date>2026/12/03 20:23:35 GMT-3</dc:date></item>
  <item rdf:about="m"><title>PROD-RES-manual-municípios-apis.pdf</title><link>https://www.gov.br/nfse/pt-br/m.pdf/view</link><dc:date>2026/11/25 15:42:50 GMT-3</dc:date></item>
</rdf:RDF>"#;

    #[test]
    fn le_o_feed_do_portal() {
        let n = itens_do_feed(FEED, "noticia").unwrap();
        assert_eq!(n.len(), 3, "{n:?}");
        assert_eq!(n[0].titulo, "Releases 1, 2 e 3 da Nota Técnica 009 entram em produção");
        assert_eq!(n[0].data, "2026-12-04T18:13");
        assert!(n.iter().all(|i| i.link.starts_with(PREFIXO_LINK)));
        let d = itens_do_feed(FEED, "documento").unwrap();
        assert_eq!(d.iter().map(|i| i.titulo.as_str()).collect::<Vec<_>>(), [
            "Releases 1, 2 e 3 da Nota Técnica 009 entram em produção",
            "Esquemas XSD Produção Restrita 20261208",
        ]);
        assert!(itens_do_feed("<html>", "noticia").is_err());
        assert_eq!(titulo_de_documento("ANEXO_I-SEFIN_ADN-DPS_NFSe-v1.02-20261208.xlsx"), "ANEXO I-SEFIN ADN-DPS NFSe-v1.02-20261208");
        assert_eq!(titulo_de_documento("Nota Técnica Nº 009 v1.02"), "Nota Técnica Nº 009 v1.02");
        assert_eq!(titulo_de_documento("manual.pdf"), "manual");
    }

    #[test]
    fn le_o_corpo_da_noticia() {
        let html = r#"<html><head><script>x()</script></head><body>
<p class="documentDescription">  Resumo &amp; destaque </p>
<div id="parent-fieldname-text" class=""><div property="rnews:articleBody"><div class="br-message warning">
  <div class="icon"><i class="fas"></i></div>
  <div class="content"><p><strong>Atualização:</strong> adiada para 08/12.</p></div>
</div>
<p>A SE/CGNFS-e informa que a <b>NT 009</b> avança. Veja <a href="/nfse/pt-br/cronograma" class="x">aqui</a>.</p>
<ul><li>Item um</li><li>Item <a href="javascript:alert(1)">dois</a></li></ul>
<h3>Intertítulo</h3><p>Linha 1<br/>Linha 2</p><img src="x.png"/><style>p{}</style>
<table><tr><td>A</td><td>B</td></tr></table>
</div></div><div class="social-links"><a href="http://facebook.com">Compartilhe</a></div></body></html>"#;
        assert_eq!(descricao_da_pagina(html), "Resumo & destaque");
        let b = blocos_do_html(corpo_da_pagina(html).unwrap());
        let textos: Vec<(String, &str)> = b
            .iter()
            .map(|x| (x.trechos.iter().map(|t| t.texto.as_str()).collect::<String>(), x.tipo))
            .collect();
        assert_eq!(textos, vec![
            ("Atualização: adiada para 08/12.".to_string(), "aviso"),
            ("A SE/CGNFS-e informa que a NT 009 avança. Veja aqui.".to_string(), "p"),
            ("Item um".to_string(), "li"),
            ("Item dois".to_string(), "li"),
            ("Intertítulo".to_string(), "h"),
            ("Linha 1".to_string(), "p"),
            ("Linha 2".to_string(), "p"),
            ("A · B".to_string(), "p"),
        ]);
        assert!(b[0].trechos[0].negrito && b[0].trechos[0].texto == "Atualização:");
        assert_eq!(b[1].trechos[1].texto, "NT 009");
        assert!(b[1].trechos[1].negrito);
        let link = b[1].trechos.iter().find(|t| t.link.is_some()).unwrap();
        assert_eq!(link.link.as_deref(), Some("https://www.gov.br/nfse/pt-br/cronograma"));
        assert!(b[3].trechos.iter().all(|t| t.link.is_none()), "javascript: nunca vira link");
        assert!(ler("https://mal.com/x").is_err());
    }

    #[test]
    fn corpo_com_aspas_curvas_logo_apos_o_menor_que() {
        // "<< “" fazia a comparação de "<div" cortar o caractere de 3 bytes ao meio (panic).
        let html = "<div property=\"rnews:articleBody\"><p>a << “b” 1<é</p><div>x</div></div><p>fora</p>";
        let corpo = corpo_da_pagina(html).unwrap();
        assert!(corpo.ends_with("<div>x</div>"));
        let b = blocos_do_html(corpo);
        assert_eq!(b.len(), 2);
    }

    #[test]
    fn datas_do_portal() {
        assert_eq!(data_do_feed("2026/12/08 15:42:48 GMT-3").as_deref(), Some("2026-12-08T15:42"));
        assert_eq!(data_do_feed(" 2026/01/02 07:05:00 GMT-3 ").as_deref(), Some("2026-01-02T07:05"));
        for ruim in ["", "2026-12-08 15:42", "2026/12/8 15:42:00", "2026/12/08", "2026/12/08 1:42"] {
            assert_eq!(data_do_feed(ruim), None, "{ruim}");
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
