//! Download das tabelas tributárias oficiais (cIndOp, cClassTrib e Anexo VIII).
//!
//! Fonte principal: o banco da calculadora oficial do IBS/CBS (Receita Federal/Serpro), que vem
//! no pacote offline da calculadora. A calculadora de produção (consumo.tributos.gov.br)
//! alimenta Produção; a do piloto (piloto-cbs.tributos.gov.br), Homologação. Do zip de ~80 MB
//! só o arquivo do banco (~1,3 MB comprimido) é lido, por faixas HTTP (Range); antes, o índice
//! do zip diz se o banco mudou (CRC e tamanho), e nada mais é baixado quando não mudou.
//!
//! Reserva, se o pacote falhar: a API de dados abertos da mesma calculadora (cIndOp e
//! cClassTrib vigentes hoje) e a planilha do Anexo VIII publicada no gov.br/nfse.
//!
//! Conferência antes de usar: o cIndOp vigente hoje tem de ser igual a UMA tabela publicada
//! (Anexo C ou Anexo VII do gov.br/nfse) e o cClassTrib, igual ao do Conformidade Fácil. O Anexo
//! VIII é comparado com a planilha do gov.br só como nota (o banco da Receita e a planilha ainda
//! diferem em algumas linhas). Quando um portal não responde, a comparação usa a cópia que veio
//! com o programa. Uma versão com divergência entra na lista, mas não vira a padrão.
//!
//! Segurança: só HTTPS, com a validação normal do certificado, e só os hosts oficiais abaixo;
//! do zip só se lê a entrada do banco, com limite de tamanho; o banco é aberto somente para
//! leitura, sem confiar no esquema (nada dele é executado), e só tabelas são consultadas.
use std::collections::BTreeSet;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

use crate::catalogo::{self, Classe, Correl, Indop, Tabelas, Versao, Vigencia, item_digitos, so_digitos};
use crate::despacho::Avisar;
use crate::erro::{Erro, Res};
use crate::rede::Sessao;

/// (ambiente, endereço da API da calculadora).
const CALCULADORAS: [(&str, &str); 2] = [
    ("1", "https://consumo.tributos.gov.br/servico/calcular-tributos-consumo/api/calculadora"),
    ("2", "https://piloto-cbs.tributos.gov.br/servico/calculadora-consumo/api/calculadora"),
];
const URL_CFF: &str = "https://dfe-portal.svrs.rs.gov.br/CFF/ClassificacaoTributaria";
/// Arquivos das pastas "Documentação RTC" e "Documentação atual" do gov.br/nfse, pela API do portal
/// (desde 18/12/2026 as páginas vêm sem os links no HTML, ver noticias.rs).
const URL_RTC: &str =
    "https://www.gov.br/nfse/++api++/pt-br/biblioteca/documentacao-tecnica/rtc/@search?portal_type=File&b_size=200";
const URL_DOC_ATUAL: &str =
    "https://www.gov.br/nfse/++api++/pt-br/biblioteca/documentacao-tecnica/documentacao-atual/@search?portal_type=File&b_size=200";
/// Hosts aceitos (o do pacote é um balde do Serpro: *.hcs.serpro.gov.br).
const HOSTS: [&str; 4] = [
    "consumo.tributos.gov.br",
    "piloto-cbs.tributos.gov.br",
    "www.gov.br",
    "dfe-portal.svrs.rs.gov.br",
];
const SUFIXO_SERPRO: &str = ".hcs.serpro.gov.br";

/// Limites: páginas e planilhas, o banco comprimido, o banco aberto e o total lido do zip.
const LIMITE_PAGINA: u64 = 16 << 20;
const LIMITE_COMPRIMIDO: u64 = 16 << 20;
const LIMITE_BANCO: u64 = 64 << 20;
const LIMITE_ZIP: u64 = 32 << 20;
const BLOCO: u64 = 256 << 10;

/// Mínimos de sanidade de uma fotografia.
const MIN_INDOP: usize = 15;
const MIN_CLASSES: usize = 30;
const MIN_CORRELACOES: usize = 500;

// ------------------------------------------------------------------------------------------- //
// Rede
// ------------------------------------------------------------------------------------------- //
fn host_de(url: &str) -> Option<String> {
    let resto = url.strip_prefix("https://")?;
    let autoridade = resto.split(['/', '?', '#']).next()?;
    if autoridade.contains('@') {
        return None;
    }
    let host = autoridade.split(':').next()?.to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Só HTTPS e só os hosts oficiais.
pub fn host_permitido(url: &str) -> bool {
    host_de(url).is_some_and(|h| {
        HOSTS.contains(&h.as_str()) || (h.ends_with(SUFIXO_SERPRO) && h.len() > SUFIXO_SERPRO.len())
    })
}

fn conferir_host(url: &str) -> Res<()> {
    if host_permitido(url) {
        Ok(())
    } else {
        Err(Erro::valor(format!("Endereço fora dos portais oficiais recusado: {url}")))
    }
}

fn sessao() -> Res<Sessao> {
    Sessao::nova(None, crate::rede::Tempo { conectar: 10.0, ler: 60.0 }, "Baiacu-NFS-e (tabelas)", false)
}

/// GET de um endereço oficial; também confere o endereço final (depois de redirecionamentos).
fn baixar(s: &Sessao, url: &str) -> Res<Vec<u8>> {
    conferir_host(url)?;
    let r = s.get_ate(url, &[], LIMITE_PAGINA)?;
    conferir_host(&r.url)?;
    if r.status != 200 {
        return Err(Erro::valor(format!("O portal respondeu {} em {url}.", r.status)));
    }
    Ok(r.corpo)
}

fn baixar_json(s: &Sessao, url: &str) -> Res<Value> {
    serde_json::from_slice(&baixar(s, url)?).map_err(|_| Erro::valor(format!("Resposta ilegível de {url}.")))
}

/// Leitura de um zip remoto por faixas (HTTP Range), com blocos guardados na memória.
struct ZipRemoto<'a> {
    sessao: &'a Sessao,
    url: String,
    tamanho: u64,
    pos: u64,
    faixas: Vec<(u64, Vec<u8>)>,
    lidos: u64,
}

fn faixa_de(cabecalho: &str) -> Option<(u64, u64, u64)> {
    // "bytes 100-199/5000"
    let resto = cabecalho.trim().strip_prefix("bytes ")?;
    let (faixa, total) = resto.split_once('/')?;
    let (a, b) = faixa.split_once('-')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?, total.trim().parse().ok()?))
}

impl<'a> ZipRemoto<'a> {
    /// Lê o fim do arquivo (onde fica o índice do zip). Devolve também a data do arquivo.
    fn abrir(sessao: &'a Sessao, url: &str) -> Res<(ZipRemoto<'a>, String)> {
        let mut z = ZipRemoto { sessao, url: url.to_string(), tamanho: 0, pos: 0, faixas: Vec::new(), lidos: 0 };
        let r = z.pedir(&format!("bytes=-{BLOCO}"))?;
        let (ini, fim, total) = r
            .cabecalho("content-range")
            .and_then(faixa_de)
            .ok_or_else(|| Erro::valor("O servidor do pacote não aceitou a leitura por partes."))?;
        if fim + 1 != total || r.corpo.len() as u64 != fim - ini + 1 {
            return Err(Erro::valor("O servidor do pacote mandou uma parte diferente da pedida."));
        }
        z.tamanho = total;
        z.lidos = r.corpo.len() as u64;
        z.faixas.push((ini, r.corpo.clone()));
        let data = r
            .cabecalho("last-modified")
            .and_then(|d| chrono::DateTime::parse_from_rfc2822(d).ok())
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        Ok((z, data))
    }

    fn pedir(&self, faixa: &str) -> Res<crate::rede::Resposta> {
        let r = self.sessao.get_ate(&self.url, &[("Range", faixa)], BLOCO + 4096)?;
        conferir_host(&r.url)?;
        if r.status != 206 {
            return Err(Erro::valor(format!("O servidor do pacote respondeu {} à leitura por partes.", r.status)));
        }
        Ok(r)
    }

    fn buscar(&mut self, pos: u64) -> std::io::Result<usize> {
        let ini = pos / BLOCO * BLOCO;
        let fim = (ini + BLOCO).min(self.tamanho) - 1;
        let falha = |m: String| std::io::Error::other(m);
        if self.lidos + (fim - ini + 1) > LIMITE_ZIP {
            return Err(falha("O pacote pediu mais dados que o limite.".into()));
        }
        let r = self.pedir(&format!("bytes={ini}-{fim}")).map_err(|e| falha(e.msg))?;
        let ok = r.cabecalho("content-range").and_then(faixa_de).is_some_and(|(a, b, t)| a == ini && b == fim && t == self.tamanho);
        if !ok || r.corpo.len() as u64 != fim - ini + 1 {
            return Err(falha("O servidor do pacote mandou uma parte diferente da pedida.".into()));
        }
        self.lidos += r.corpo.len() as u64;
        self.faixas.push((ini, r.corpo));
        Ok(self.faixas.len() - 1)
    }
}

impl Read for ZipRemoto<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() || self.pos >= self.tamanho {
            return Ok(0);
        }
        let pos = self.pos;
        let i = match self.faixas.iter().position(|(ini, d)| pos >= *ini && pos < ini + d.len() as u64) {
            Some(i) => i,
            None => self.buscar(pos)?,
        };
        let (ini, dados) = &self.faixas[i];
        let off = (pos - ini) as usize;
        let n = buf.len().min(dados.len() - off);
        buf[..n].copy_from_slice(&dados[off..off + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for ZipRemoto<'_> {
    fn seek(&mut self, de: SeekFrom) -> std::io::Result<u64> {
        let nova = match de {
            SeekFrom::Start(p) => p as i128,
            SeekFrom::End(d) => self.tamanho as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if nova < 0 {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "posição negativa"));
        }
        self.pos = nova as u64;
        Ok(self.pos)
    }
}

/// O banco de dados de dentro do pacote da calculadora.
struct BancoBaixado {
    bytes: Vec<u8>,
    url: String,
    data_pacote: String,
    crc32: u32,
    tamanho: u64,
}

/// Lê o banco do pacote. `ja_tem(crc, tamanho)` diz se esse banco já foi baixado: então nada
/// mais é lido e volta `None`.
fn banco_do_pacote(s: &Sessao, base: &str, ja_tem: &dyn Fn(u32, u64) -> bool) -> Res<Option<BancoBaixado>> {
    let pedido = baixar_json(s, &format!("{base}/download/url?platform=jar"))?;
    let url = pedido["downloadUrl"].as_str().unwrap_or("").to_string();
    if url.is_empty() {
        return Err(Erro::valor("A calculadora não informou o endereço do pacote."));
    }
    conferir_host(&url)?;
    let (remoto, data_pacote) = ZipRemoto::abrir(s, &url)?;
    // Início conhecido: sem isso a biblioteca varre o arquivo de trás para a frente procurando
    // onde o zip começa, o que leria dezenas de MB pela rede.
    let config = zip::read::Config { archive_offset: zip::read::ArchiveOffset::Known(0) };
    let mut zip = zip::ZipArchive::with_config(config, remoto).map_err(|e| Erro::valor(format!("Pacote da calculadora ilegível: {e}")))?;
    let mut nomes: Vec<String> = zip
        .file_names()
        .filter_map(Result::ok)
        .map(|n| n.into_owned())
        .filter(|n| n.ends_with(".db") && n.contains("/db/"))
        .collect();
    nomes.sort_by_key(|n| !n.contains("calculadora"));
    let nome = nomes.into_iter().next().ok_or_else(|| Erro::valor("O pacote da calculadora não trouxe o banco de dados."))?;
    let mut arq = zip.by_name(&nome).map_err(|e| Erro::valor(format!("Pacote da calculadora ilegível: {e}")))?;
    let (crc32, tamanho) = (arq.crc32(), arq.size());
    if arq.compressed_size() > LIMITE_COMPRIMIDO || tamanho > LIMITE_BANCO {
        return Err(Erro::valor("O banco do pacote passou do tamanho esperado."));
    }
    if ja_tem(crc32, tamanho) {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(tamanho as usize);
    // O zip confere o CRC ao chegar ao fim da entrada.
    (&mut arq)
        .take(LIMITE_BANCO + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Erro::valor(format!("Falha ao ler o banco do pacote: {e}")))?;
    if bytes.len() as u64 != tamanho {
        return Err(Erro::valor("O banco do pacote veio incompleto."));
    }
    drop(arq);
    let lidos = zip.into_inner().lidos;
    crate::registro::info("catalogo", &format!("Banco da calculadora lido do pacote: {} bytes pela rede ({} bytes aberto).", lidos, tamanho));
    Ok(Some(BancoBaixado { bytes, url, data_pacote, crc32, tamanho }))
}

// ------------------------------------------------------------------------------------------- //
// Leitura do banco oficial
// ------------------------------------------------------------------------------------------- //
/// Tabelas e versão do banco da calculadora, já no formato do Baiacu.
pub struct LidoDoBanco {
    pub tabelas: Tabelas,
    pub versao_db: String,
    pub data_db: String,
}

fn so_data(v: Option<String>) -> String {
    v.map(|s| s.chars().take(10).collect::<String>()).filter(|s| catalogo::data_valida(s)).unwrap_or_default()
}

/// Lê as três tabelas de um banco da calculadora (arquivo em disco), somente para leitura.
pub fn tabelas_do_banco(caminho: &std::path::Path) -> Res<LidoDoBanco> {
    use rusqlite::{Connection, OpenFlags};
    let mudou = |e: rusqlite::Error| Erro::valor(format!("O banco da calculadora mudou de formato: {e}"));
    let con = Connection::open_with_flags(caminho, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| Erro::valor(format!("Banco da calculadora ilegível: {e}")))?;
    // Nada do esquema do banco é executado: sem funções em visões/gatilhos, sem gravação.
    con.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA query_only = ON;").map_err(mudou)?;
    let integro: String = con.query_row("PRAGMA quick_check", [], |r| r.get(0)).map_err(mudou)?;
    if integro != "ok" {
        return Err(Erro::valor("O banco da calculadora veio corrompido."));
    }
    let precisa = [
        "INDICADOR_OPERACAO_IBS_CBS",
        "CLASSIF_NBS_INDOP_LC",
        "CLASSIFICACAO_TRIBUTARIA",
        "SITUACAO_TRIBUTARIA",
        "TIPO_DFE",
        "TIPO_DFE_CLASSIFICACAO",
        "VERSAO_BASE_DADO",
    ];
    for nome in precisa {
        let n: i64 = con
            .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [nome], |r| r.get(0))
            .map_err(mudou)?;
        if n != 1 {
            return Err(Erro::valor(format!("O banco da calculadora mudou de formato: falta a tabela {nome}.")));
        }
    }
    let (versao_db, data_db): (String, String) = con
        .query_row(
            "SELECT VRBD_VERSAO_BASE_DADO, VRBD_DATA FROM VERSAO_BASE_DADO ORDER BY VRBD_ID DESC LIMIT 1",
            [],
            |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get::<_, Option<String>>(1)?.unwrap_or_default())),
        )
        .map_err(mudou)?;

    let mut st = con
        .prepare(
            "SELECT IOIC_CD, IOIC_TIPO_OPERACAO, IOIC_LOCAL_INCIDENCIA, IOIC_INICIO_VIGENCIA, IOIC_FIM_VIGENCIA
             FROM INDICADOR_OPERACAO_IBS_CBS ORDER BY IOIC_CD, IOIC_INICIO_VIGENCIA",
        )
        .map_err(mudou)?;
    let indop: Vec<Indop> = st
        .query_map([], |r| {
            Ok(Indop {
                codigo: format!("{:0>6}", so_digitos(&r.get::<_, Option<String>>(0)?.unwrap_or_default())),
                tipo: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                local: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                vig: Vigencia { ini: so_data(r.get(3)?), fim: so_data(r.get(4)?) },
            })
        })
        .map_err(mudou)?
        .collect::<Result<_, _>>()
        .map_err(mudou)?;

    // Classificações da NFS-e: a vigência é a interseção da classificação com o vínculo ao
    // documento (TIPO_DFE_CLASSIFICACAO).
    let mut st = con
        .prepare(
            "SELECT s.SITR_CD, s.SITR_DESCRICAO, c.CLTR_CD, c.CLTR_DESCRICAO,
                    max(c.CLTR_INICIO_VIGENCIA, t.TDCL_INICIO_VIGENCIA),
                    min(coalesce(c.CLTR_FIM_VIGENCIA, '9999-12-31'), coalesce(t.TDCL_FIM_VIGENCIA, '9999-12-31'))
             FROM CLASSIFICACAO_TRIBUTARIA c
             JOIN SITUACAO_TRIBUTARIA s ON s.SITR_ID = c.CLTR_SITR_ID
             JOIN TIPO_DFE_CLASSIFICACAO t ON t.TDCL_CLTR_ID = c.CLTR_ID
             JOIN TIPO_DFE d ON d.TPDF_ID = t.TDCL_TPDF_ID
             WHERE d.TPDF_SIGLA = 'NFS-e'
             ORDER BY s.SITR_CD, c.CLTR_CD",
        )
        .map_err(mudou)?;
    let classtrib: Vec<Classe> = st
        .query_map([], |r| {
            let fim = so_data(r.get(5)?);
            Ok(Classe {
                cst: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                cst_nome: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                codigo: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                descricao: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                vig: Vigencia { ini: so_data(r.get(4)?), fim: if fim == "9999-12-31" { String::new() } else { fim } },
            })
        })
        .map_err(mudou)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(mudou)?
        .into_iter()
        .filter(|c| c.vig.fim.is_empty() || c.vig.ini <= c.vig.fim)
        .collect();

    let mut st = con
        .prepare(
            "SELECT n.CNIL_LSLC_CD, n.CNIL_NBS_CD, i.IOIC_CD, c.CLTR_CD, n.CNIL_INICIO_VIGENCIA, n.CNIL_FIM_VIGENCIA
             FROM CLASSIF_NBS_INDOP_LC n
             JOIN CLASSIFICACAO_TRIBUTARIA c ON c.CLTR_ID = n.CNIL_CLTR_ID
             LEFT JOIN INDICADOR_OPERACAO_IBS_CBS i ON i.IOIC_ID = n.CNIL_IOIC_ID",
        )
        .map_err(mudou)?;
    let mut anexo8: Vec<Correl> = st
        .query_map([], |r| {
            Ok(Correl {
                item: item_digitos(&r.get::<_, Option<String>>(0)?.unwrap_or_default()),
                nbs: so_digitos(&r.get::<_, Option<String>>(1)?.unwrap_or_default()),
                indop: so_digitos(&r.get::<_, Option<String>>(2)?.unwrap_or_default()),
                cclass: so_digitos(&r.get::<_, Option<String>>(3)?.unwrap_or_default()),
                vig: Vigencia { ini: so_data(r.get(4)?), fim: so_data(r.get(5)?) },
            })
        })
        .map_err(mudou)?
        .collect::<Result<_, _>>()
        .map_err(mudou)?;
    anexo8.retain(|l| !l.item.is_empty() && !l.nbs.is_empty() && !l.cclass.is_empty());
    anexo8.sort();
    anexo8.dedup();
    Ok(LidoDoBanco {
        tabelas: Tabelas { indop: Some(indop), classtrib: Some(classtrib), anexo8: Some(anexo8) },
        versao_db,
        data_db: data_db.chars().take(10).collect(),
    })
}

/// Grava os bytes do banco num arquivo temporário (só o Baiacu o abre) e lê as tabelas.
fn ler_banco_baixado(bytes: &[u8]) -> Res<LidoDoBanco> {
    if bytes.len() < 100 || !bytes.starts_with(b"SQLite format 3\0") {
        return Err(Erro::valor("O arquivo do pacote não é um banco de dados."));
    }
    let mut copia = bytes.to_vec();
    // Modo de diário antigo (sem WAL): abrir para leitura não cria arquivos ao lado.
    copia[18] = 1;
    copia[19] = 1;
    let pasta = catalogo::pasta_tabelas();
    std::fs::create_dir_all(&pasta)?;
    let caminho = pasta.join(format!(".banco-{}.db", std::process::id()));
    std::fs::write(&caminho, &copia)?;
    let r = tabelas_do_banco(&caminho);
    let _ = std::fs::remove_file(&caminho);
    r
}

// ------------------------------------------------------------------------------------------- //
// Reserva: API de dados abertos da calculadora + planilha do Anexo VIII
// ------------------------------------------------------------------------------------------- //
fn tabelas_da_api(s: &Sessao, base: &str, hoje: &str, anexo8: Option<Vec<Correl>>) -> Res<Tabelas> {
    let lista = baixar_json(s, &format!("{base}/nfse/indicador-operacao?dataOcorrenciaFatoGerador={hoje}"))?;
    let t = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let indop: Vec<Indop> = lista
        .as_array()
        .ok_or_else(|| Erro::valor("A API da calculadora mudou: indicadores ilegíveis."))?
        .iter()
        .map(|i| Indop {
            codigo: format!("{:0>6}", so_digitos(&t(i, "cIndOp"))),
            tipo: t(i, "tipoOperacao"),
            local: t(i, "localIncidencia"),
            vig: Vigencia::default(),
        })
        .collect();
    let lista = baixar_json(
        s,
        &format!("{base}/dados-abertos/classificacoes-tributarias/cbs-ibs/por-atores?data={hoje}&siglaDfe=NFSE"),
    )?;
    // A API não traz o nome do CST: vem da tabela fixa (o CST são os 3 primeiros dígitos).
    let nomes = catalogo::cst_options("1", hoje);
    let classtrib: Vec<Classe> = lista
        .as_array()
        .ok_or_else(|| Erro::valor("A API da calculadora mudou: classificações ilegíveis."))?
        .iter()
        .filter_map(|c| {
            let codigo = so_digitos(&t(c, "codigo"));
            let cst = codigo.get(..3)?.to_string();
            let nome = nomes
                .iter()
                .find(|(k, _)| *k == cst)
                .and_then(|(_, r)| r.split_once(" - ").map(|(_, n)| n.to_string()))
                .unwrap_or_else(|| t(c, "descricaoTratamentoTributario"));
            Some(Classe { cst, cst_nome: nome, codigo, descricao: t(c, "descricao"), vig: Vigencia::default() })
        })
        .collect();
    Ok(Tabelas { indop: Some(indop), classtrib: Some(classtrib), anexo8 })
}

// ------------------------------------------------------------------------------------------- //
// Planilhas publicadas (conferência e reserva)
// ------------------------------------------------------------------------------------------- //
/// Endereços das planilhas .xlsx de uma pasta do portal (resposta do `@search`) que passam no
/// filtro (nome em minúsculas).
fn links_xlsx(busca: &str, filtro: impl Fn(&str) -> bool) -> Vec<String> {
    let resposta: Value = serde_json::from_str(busca).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for url in resposta["items"].as_array().into_iter().flatten().filter_map(|i| i["@id"].as_str()) {
        let nome = url.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
        if nome.ends_with(".xlsx") && filtro(&nome) && !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
    }
    out
}

/// Baixa uma planilha do portal. O endereço do arquivo abre a página dele; o conteúdo está em
/// `@@download/file`.
fn baixar_planilha(s: &Sessao, url: &str) -> Res<Vec<u8>> {
    baixar(s, &format!("{url}/@@download/file"))
}

/// Versão no nome do arquivo ("v1-03-00" → (1, 3, 0); "v1.01" → (1, 1, 0)). Uma data depois
/// da versão ("v1.00-20251210") não é confundida com a terceira parte.
fn versao_do_nome(nome: &str) -> (u32, u32, u32) {
    let Ok(rx) = regex::Regex::new(r"v(\d+)[-.](\d+)(?:[-.](\d{1,2})\b)?") else { return (0, 0, 0) };
    rx.captures(&nome.to_ascii_lowercase())
        .map(|v| {
            let n = |i: usize| v.get(i).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
            (n(1), n(2), n(3))
        })
        .unwrap_or_default()
}

fn rotulo_versao(nome: &str) -> String {
    match versao_do_nome(nome) {
        (0, 0, 0) => String::new(),
        (a, b, 0) => format!("v{a}.{b:02}"),
        (a, b, c) => format!("v{a}.{b:02}.{c:02}"),
    }
}

fn mais_novo(links: Vec<String>) -> Option<String> {
    links.into_iter().max_by_key(|u| versao_do_nome(u.rsplit('/').next().unwrap_or("")))
}

/// O link do Anexo VIII mais novo na pasta de documentação RTC (pela versão no nome).
pub fn link_anexo_viii(busca: &str) -> Option<String> {
    mais_novo(links_xlsx(busca, |n| n.contains("anexoviii") || n.contains("anexo_viii") || n.contains("anexo-viii")))
}

/// O link do Anexo VII (cIndOp do leiaute novo) mais novo na pasta RTC.
pub fn link_anexo_vii(busca: &str) -> Option<String> {
    // "anexovii-indop…": tirar os separadores juntaria "vii" e "indop" num falso "viii".
    let vii = |n: &str| {
        let resto = n.strip_prefix("anexo").unwrap_or("");
        let resto = resto.strip_prefix(['_', '-']).unwrap_or(resto);
        resto.strip_prefix("vii").is_some_and(|r| r.starts_with(['_', '-']))
    };
    mais_novo(links_xlsx(busca, |n| vii(n) && n.contains("indop")))
}

/// O link do Anexo C (cIndOp de produção) na pasta da documentação atual.
pub fn link_anexo_c(busca: &str) -> Option<String> {
    mais_novo(links_xlsx(busca, |n| n.replace(['_', '-'], "").starts_with("anexoc") && n.contains("indop")))
}

fn normalizar(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfd().filter(|c| c.is_ascii()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Indicadores da operação de uma planilha publicada (Anexo C ou Anexo VII), pelo cabeçalho.
pub fn indop_da_planilha(bytes: &[u8]) -> Res<Vec<Indop>> {
    let linhas = crate::planilha::ler_xlsx(bytes, None, true)?;
    let (&pos, cab) = linhas
        .iter()
        .find(|(_, l)| l.values().any(|c| normalizar(c).starts_with("codigo indop")))
        .ok_or_else(|| Erro::valor("A planilha do cIndOp mudou de formato: cabeçalho não encontrado."))?;
    let col = |f: &dyn Fn(&str) -> bool| cab.iter().find_map(|(&i, c)| f(&normalizar(c)).then_some(i));
    let codigo = col(&|c| c.starts_with("codigo indop")).unwrap_or(0);
    let tipo = col(&|c| c.starts_with("tipo de operacao"));
    let local = col(&|c| c.starts_with("local do fornecimento"));
    let mut vistos = BTreeSet::new();
    let mut out = Vec::new();
    for (_, l) in linhas.range(pos + 1..) {
        let campo = |i: Option<usize>| i.and_then(|i| l.get(&i)).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        // Só a célula que é um código (notas de rodapé como "(1) Localidade…" ficam fora).
        let bruto = campo(Some(codigo));
        let bruto = bruto.strip_suffix(".0").unwrap_or(&bruto);
        if !(5..=6).contains(&bruto.len()) || !bruto.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let c = bruto.to_string();
        let c = format!("{c:0>6}");
        if vistos.insert(c.clone()) {
            out.push(Indop { codigo: c, tipo: campo(tipo), local: campo(local), vig: Vigencia::default() });
        }
    }
    if out.len() < MIN_INDOP {
        return Err(Erro::valor(format!("A planilha do cIndOp trouxe só {} códigos.", out.len())));
    }
    Ok(out)
}

/// Linhas completas do Anexo VIII (aba "tabela geral"), pelas colunas do cabeçalho.
pub fn correlacoes_do_anexo(bytes: &[u8]) -> Res<Vec<Value>> {
    let linhas = crate::planilha::ler_xlsx(bytes, Some("tabela geral"), true)
        .or_else(|_| crate::planilha::ler_xlsx(bytes, None, true))?;
    let norm = |s: &str| s.trim().to_lowercase();
    let (&pos_cab, cab) = linhas
        .iter()
        .find(|(_, l)| l.values().any(|c| norm(c) == "nbs") && l.values().any(|c| norm(c) == "cclasstrib"))
        .ok_or_else(|| Erro::valor("O Anexo VIII mudou de formato: cabeçalho não encontrado."))?;
    let col = |f: &dyn Fn(&str) -> bool| cab.iter().find_map(|(&i, c)| f(&norm(c)).then_some(i));
    let (Some(item), Some(nbs), Some(indop), Some(classe)) = (
        col(&|c| c.starts_with("item")),
        col(&|c| c == "nbs"),
        col(&|c| c == "indop" || c == "cindop"),
        col(&|c| c == "cclasstrib"),
    ) else {
        return Err(Erro::valor("O Anexo VIII mudou de formato: faltam colunas."));
    };
    let mut vistos = BTreeSet::new();
    for (_, l) in linhas.range(pos_cab + 1..) {
        let campo = |i: usize| l.get(&i).map(|s| s.trim().to_string()).unwrap_or_default();
        let (it, nb, op, cl) = (campo(item), so_digitos(&campo(nbs)), so_digitos(&campo(indop)), so_digitos(&campo(classe)));
        if it.is_empty() || nb.is_empty() || cl.is_empty() {
            continue;
        }
        let op = if op.is_empty() { op } else { format!("{op:0>6}") };
        vistos.insert((it, nb, op, format!("{cl:0>6}")));
    }
    Ok(vistos.into_iter().map(|(a, b, c, d)| json!([a, b, c, d])).collect())
}

fn correl_do_anexo(bytes: &[u8]) -> Res<Vec<Correl>> {
    Ok(correlacoes_do_anexo(bytes)?
        .iter()
        .map(|l| {
            let c = |i: usize| l[i].as_str().unwrap_or("").to_string();
            Correl { item: item_digitos(&c(0)), nbs: c(1), indop: c(2), cclass: c(3), vig: Vigencia::default() }
        })
        .collect())
}

/// As classificações da página do Conformidade Fácil (JSON embutido em `dadosOriginais`):
/// só as que valem para NFS-e e estão vigentes em `hoje` (AAAA-MM-DD).
pub fn classificacoes_do_cff(html: &str, hoje: &str) -> Res<Vec<Value>> {
    let ilegivel = || Erro::valor("A página do Conformidade Fácil mudou: a tabela não foi encontrada.");
    let ini = html.find("var dadosOriginais = ").ok_or_else(ilegivel)? + 21;
    let mut fluxo = serde_json::Deserializer::from_str(&html[ini..]).into_iter::<Value>();
    let dados = fluxo.next().ok_or_else(ilegivel)?.map_err(|_| ilegivel())?;
    let data = |v: &Value| v.as_str().map(|s| s.chars().take(10).collect::<String>());
    let t = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = Vec::new();
    for cst in dados.as_array().ok_or_else(ilegivel)? {
        for c in cst["ClassificacoesTributarias"].as_array().into_iter().flatten() {
            let inicio = data(&c["DthIniVig"]).unwrap_or_default();
            let fim = data(&c["DthFimVig"]);
            if c["IndNfse"] == true && inicio.as_str() <= hoje && fim.as_deref().is_none_or(|f| f >= hoje) {
                out.push(json!({
                    "cst": t(cst, "Cst"),
                    "cst_nome": t(cst, "NomeCst"),
                    "codigo": t(c, "CodClassTrib"),
                    "descricao": t(c, "NomeClassTrib"),
                }));
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------- //
// Sanidade e conferência
// ------------------------------------------------------------------------------------------- //
/// Recusa uma fotografia com códigos fora do formato, poucas linhas, vigências inválidas ou
/// nada vigente hoje.
pub fn conferir_sanidade(t: &Tabelas, hoje: &str) -> Res<()> {
    let vig_ok = |v: &Vigencia| {
        (v.ini.is_empty() || catalogo::data_valida(&v.ini))
            && (v.fim.is_empty() || catalogo::data_valida(&v.fim))
            && (v.ini.is_empty() || v.fim.is_empty() || v.ini <= v.fim)
    };
    let recusa = |m: String| Err(Erro::valor(format!("Tabela recusada: {m}")));
    let indop = t.indop.as_deref().unwrap_or_default();
    if indop.len() < MIN_INDOP {
        return recusa(format!("só {} indicadores da operação.", indop.len()));
    }
    if let Some(i) = indop.iter().find(|i| !catalogo::formato_indop(&i.codigo) || !vig_ok(&i.vig)) {
        return recusa(format!("indicador da operação inválido ({}).", i.codigo));
    }
    if indop.iter().filter(|i| i.vig.vale(hoje)).count() < MIN_INDOP {
        return recusa("poucos indicadores da operação vigentes hoje.".into());
    }
    let classes = t.classtrib.as_deref().unwrap_or_default();
    if let Some(c) = classes.iter().find(|c| !catalogo::formato_classificacao(&c.cst, &c.codigo) || !vig_ok(&c.vig)) {
        return recusa(format!("classificação tributária inválida ({} / {}).", c.cst, c.codigo));
    }
    if classes.iter().filter(|c| c.vig.vale(hoje)).count() < MIN_CLASSES {
        return recusa("poucas classificações tributárias vigentes hoje.".into());
    }
    let anexo = t.anexo8.as_deref().unwrap_or_default();
    if let Some(l) = anexo.iter().find(|l| {
        l.nbs.len() != 9 || l.cclass.len() != 6 || !(l.indop.is_empty() || l.indop.len() == 6) || !vig_ok(&l.vig)
    }) {
        return recusa(format!("linha do Anexo VIII inválida (NBS {}).", l.nbs));
    }
    if anexo.iter().filter(|l| l.vig.vale(hoje)).count() < MIN_CORRELACOES {
        return recusa("poucas linhas do Anexo VIII vigentes hoje.".into());
    }
    Ok(())
}

/// Tabelas publicadas usadas para conferir: as baixadas dos portais ou, sem resposta, as
/// cópias que vieram com o programa.
#[derive(Default)]
pub struct Referencias {
    /// (nome, códigos): Anexo C e Anexo VII.
    pub indop: Vec<(String, BTreeSet<String>)>,
    pub classtrib: Option<(String, BTreeSet<(String, String)>)>,
    pub anexo8: Option<(String, BTreeSet<(String, String, String, String)>)>,
    /// Portais que não responderam (a comparação usou a cópia do programa).
    pub notas: Vec<String>,
}

fn chave_correl(l: &Correl) -> (String, String, String, String) {
    (l.item.clone(), l.nbs.clone(), l.indop.clone(), l.cclass.clone())
}

fn referencias(s: &Sessao, hoje: &str, avisar: Avisar) -> Referencias {
    let mut r = Referencias::default();
    let fixa = |id: &str| catalogo::estado_local().versoes.iter().find(|v| v.id == id).cloned();
    avisar(&json!({"etapa": "Baixando as tabelas publicadas no gov.br para conferir…"}));
    let rtc = baixar(s, URL_RTC).map(|b| String::from_utf8_lossy(&b).into_owned());
    let atual = baixar(s, URL_DOC_ATUAL).map(|b| String::from_utf8_lossy(&b).into_owned());

    // cIndOp: Anexo C (produção) e Anexo VII (leiaute novo).
    let planilhas = [
        ("Anexo C", atual.as_ref().ok().and_then(|h| link_anexo_c(h)), "fixa-anexo-c"),
        ("Anexo VII", rtc.as_ref().ok().and_then(|h| link_anexo_vii(h)), "fixa-anexo-vii"),
    ];
    for (nome, link, id_fixa) in planilhas {
        let baixado = link.as_deref().ok_or_else(|| Erro::valor("link não encontrado")).and_then(|url| {
            let lista = indop_da_planilha(&baixar_planilha(s, url)?)?;
            Ok((format!("{nome} {}", rotulo_versao(url.rsplit('/').next().unwrap_or(""))).trim().to_string(), lista))
        });
        match baixado {
            Ok((rotulo, lista)) => r.indop.push((rotulo, lista.into_iter().map(|i| i.codigo).collect())),
            Err(e) => {
                r.notas.push(format!("{nome}: o gov.br não respondeu ({}); conferido com a cópia do programa", e.msg));
                if let Some(v) = fixa(id_fixa) {
                    let codigos = v.tabelas.indop.iter().flatten().map(|i| i.codigo.clone()).collect();
                    r.indop.push((v.rotulo.replace(" (fixa)", ""), codigos));
                }
            }
        }
    }

    // cClassTrib: Conformidade Fácil.
    avisar(&json!({"etapa": "Consultando o Conformidade Fácil (cClassTrib)…"}));
    match baixar(s, URL_CFF).and_then(|b| classificacoes_do_cff(&String::from_utf8_lossy(&b), hoje)) {
        Ok(lista) if lista.len() >= MIN_CLASSES => {
            let t = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            r.classtrib = Some(("Conformidade Fácil".into(), lista.iter().map(|c| (t(c, "cst"), t(c, "codigo"))).collect()));
        }
        resultado => {
            let motivo = resultado.err().map_or("tabela incompleta".to_string(), |e| e.msg);
            r.notas.push(format!("Conformidade Fácil não respondeu ({motivo}); conferido com a cópia do programa"));
            if let Some(v) = fixa("fixa-cff") {
                let pares = v.tabelas.classtrib.iter().flatten().map(|c| (c.cst.clone(), c.codigo.clone())).collect();
                r.classtrib = Some((v.rotulo.replace(" (fixa)", ""), pares));
            }
        }
    }

    // Anexo VIII: planilha do gov.br (só nota).
    match rtc.as_ref().ok().and_then(|h| link_anexo_viii(h)) {
        Some(url) => match baixar_planilha(s, &url).and_then(|b| correl_do_anexo(&b)) {
            Ok(lista) => {
                let rotulo = format!("Anexo VIII {}", rotulo_versao(url.rsplit('/').next().unwrap_or("")));
                r.anexo8 = Some((rotulo.trim().to_string(), lista.iter().map(chave_correl).collect()));
            }
            Err(e) => r.notas.push(format!("Anexo VIII: {}", e.msg)),
        },
        None => r.notas.push("Anexo VIII não encontrado no gov.br".into()),
    }
    if r.anexo8.is_none()
        && let Some(v) = fixa("fixa-anexo-viii")
    {
        let linhas = v.tabelas.anexo8.iter().flatten().map(chave_correl).collect();
        r.anexo8 = Some((v.rotulo.replace(" (fixa)", ""), linhas));
    }
    r
}

/// Confere uma fotografia com as tabelas publicadas, pelo que vale em `hoje`.
pub fn conferir(t: &Tabelas, refs: &Referencias, hoje: &str) -> Value {
    let indop: BTreeSet<String> = t.indop.iter().flatten().filter(|i| i.vig.vale(hoje)).map(|i| i.codigo.clone()).collect();
    let igual = refs.indop.iter().find(|(_, c)| *c == indop);
    let r_indop = match igual {
        Some((nome, _)) => json!({"ok": true, "texto": format!("cIndOp igual ao {nome} ({} códigos)", indop.len())}),
        None if refs.indop.is_empty() => json!({"ok": false, "texto": "cIndOp sem tabela publicada para conferir"}),
        None => {
            let perto = refs.indop.iter().min_by_key(|(_, c)| c.symmetric_difference(&indop).count()).expect("lista não vazia");
            json!({"ok": false, "texto": format!(
                "cIndOp diferente das tabelas publicadas ({} códigos; {} só na Receita e {} só no {})",
                indop.len(), indop.difference(&perto.1).count(), perto.1.difference(&indop).count(), perto.0)})
        }
    };
    let classes: BTreeSet<(String, String)> =
        t.classtrib.iter().flatten().filter(|c| c.vig.vale(hoje)).map(|c| (c.cst.clone(), c.codigo.clone())).collect();
    let r_class = match &refs.classtrib {
        Some((nome, pub_)) if *pub_ == classes => json!({"ok": true, "texto": format!("cClassTrib igual ao {nome} ({} classificações)", classes.len())}),
        Some((nome, pub_)) => json!({"ok": false, "texto": format!(
            "cClassTrib diferente do {nome} ({} só na Receita e {} só no {nome})",
            classes.difference(pub_).count(), pub_.difference(&classes).count())}),
        None => json!({"ok": false, "texto": "cClassTrib sem tabela publicada para conferir"}),
    };
    let linhas: BTreeSet<_> = t.anexo8.iter().flatten().filter(|l| l.vig.vale(hoje)).map(chave_correl).collect();
    let r_anexo = match &refs.anexo8 {
        Some((nome, pub_)) => {
            let (iguais, so_aqui, so_la) =
                (linhas.intersection(pub_).count(), linhas.difference(pub_).count(), pub_.difference(&linhas).count());
            let texto = if so_aqui + so_la == 0 {
                format!("Anexo VIII igual ao {nome} ({iguais} linhas)")
            } else {
                format!("Anexo VIII: {iguais} linhas iguais ao {nome}, {so_aqui} só na Receita e {so_la} só na planilha (informativo)")
            };
            json!({"ok": true, "texto": texto, "diferente": so_aqui + so_la > 0})
        }
        None => json!({"ok": true, "texto": "Anexo VIII sem planilha para comparar (informativo)"}),
    };
    let ok = r_indop["ok"] == true && r_class["ok"] == true;
    json!({"ok": ok, "em": hoje, "indop": r_indop, "classtrib": r_class, "anexo8": r_anexo, "notas": refs.notas})
}

// ------------------------------------------------------------------------------------------- //
// Atualizar
// ------------------------------------------------------------------------------------------- //
fn ja_existe(amb: &str, crc32: u32, tamanho: u64) -> Option<String> {
    catalogo::estado_local()
        .versoes
        .iter()
        .find(|v| v.tipo == "receita" && v.ambiente == amb && v.meta["crc32"] == crc32 && v.meta["tamanho"] == tamanho)
        .map(|v| v.id.clone())
}

/// Baixa e confere a fotografia de um ambiente. Devolve o resultado para a tela.
fn atualizar_ambiente(s: &Sessao, amb: &str, base: &str, hoje: &str, refs: &mut Option<Referencias>, avisar: Avisar) -> Value {
    let nome = catalogo::nome_ambiente(amb);
    // A tela mostra só o andamento e o resultado; de onde veio cada tabela fica no log.
    avisar(&json!({"etapa": format!("{nome}: procurando tabelas novas…")}));
    let versao = baixar_json(s, &format!("{base}/dados-abertos/versao")).unwrap_or(Value::Null);
    let baixado_em = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let mut nota_pacote = String::new();

    let pacote = banco_do_pacote(s, base, &|crc, tam| ja_existe(amb, crc, tam).is_some());
    let (tabelas, meta) = match pacote {
        Ok(None) => {
            crate::registro::info("catalogo", &format!("{nome}: o pacote da calculadora não mudou."));
            return json!({"ambiente": amb, "ok": true, "novidade": false,
                "texto": format!("{nome}: nenhuma tabela nova.")});
        }
        Ok(Some(b)) => match ler_banco_baixado(&b.bytes) {
            Ok(lido) => {
                use sha2::{Digest, Sha256};
                let sha = hex::encode(Sha256::digest(&b.bytes));
                (lido.tabelas, json!({
                    "origem": "pacote", "fonte": b.url, "sha256": sha, "crc32": b.crc32, "tamanho": b.tamanho,
                    "versao_db": lido.versao_db, "data_db": lido.data_db,
                    "data_pacote": if b.data_pacote.is_empty() { lido.data_db.clone() } else { b.data_pacote },
                    "baixado_em": baixado_em, "versao_api": versao,
                }))
            }
            Err(e) => {
                nota_pacote = e.msg;
                (Tabelas::default(), Value::Null)
            }
        },
        Err(e) => {
            nota_pacote = e.msg;
            (Tabelas::default(), Value::Null)
        }
    };
    let (tabelas, meta) = if meta.is_null() {
        crate::registro::aviso("catalogo", &format!("{nome}: pacote da calculadora indisponível ({nota_pacote}); usando a API."));
        avisar(&json!({"etapa": format!("{nome}: procurando tabelas novas por outro caminho…")}));
        let anexo8 = refs_ou_baixar(s, hoje, refs, avisar).anexo8.as_ref().map(|(_, l)| {
            l.iter()
                .map(|(i, n, o, c)| Correl { item: i.clone(), nbs: n.clone(), indop: o.clone(), cclass: c.clone(), vig: Vigencia::default() })
                .collect()
        });
        match tabelas_da_api(s, base, hoje, anexo8) {
            Ok(t) => {
                let sha = t.resumo();
                (t, json!({"origem": "api", "fonte": base, "sha256": sha, "baixado_em": baixado_em,
                    "data_pacote": hoje, "versao_db": versao["versaoDb"], "data_db": versao["dataVersaoDb"],
                    "nota_pacote": nota_pacote}))
            }
            Err(e) => {
                crate::registro::aviso("catalogo", &format!("{nome}: API da calculadora indisponível ({}).", e.msg));
                return json!({"ambiente": amb, "ok": false,
                    "texto": format!("{nome}: não foi possível baixar as tabelas novas. As tabelas em uso continuam.")});
            }
        }
    } else {
        (tabelas, meta)
    };
    if let Err(e) = conferir_sanidade(&tabelas, hoje) {
        crate::registro::aviso("catalogo", &format!("{nome}: {} ({}).", e.msg, meta["fonte"].as_str().unwrap_or("")));
        return json!({"ambiente": amb, "ok": false,
            "texto": format!("{nome}: as tabelas baixadas vieram incompletas e foram descartadas. As tabelas em uso continuam.")});
    }
    let sha = meta["sha256"].as_str().unwrap_or("").to_string();
    if catalogo::estado_local().versoes.iter().any(|v| v.tipo == "receita" && v.ambiente == amb && v.meta["sha256"] == sha.as_str()) {
        crate::registro::info("catalogo", &format!("{nome}: as tabelas baixadas são iguais às guardadas ({sha})."));
        return json!({"ambiente": amb, "ok": true, "novidade": false,
            "texto": format!("{nome}: nenhuma tabela nova.")});
    }
    let referencias = refs_ou_baixar(s, hoje, refs, avisar);
    avisar(&json!({"etapa": format!("{nome}: conferindo as tabelas novas…")}));
    let conferencia = conferir(&tabelas, referencias, hoje);
    let mut meta = meta;
    meta["conferencia"] = conferencia.clone();
    let versao = Versao {
        id: format!("receita-{amb}-{}", &sha[..12.min(sha.len())]),
        tipo: "receita".into(),
        ambiente: amb.into(),
        rotulo: catalogo::rotulo_receita(&meta, false),
        meta,
        embutida: false,
        tabelas,
    };
    if let Err(e) = catalogo::gravar_versao(&versao) {
        return json!({"ambiente": amb, "ok": false, "texto": format!("{nome}: não foi possível gravar ({}).", e.msg)});
    }
    let conferida = conferencia["ok"] == true;
    let trocadas = match catalogo::adotar_versao_nova(amb, &versao.id, conferida) {
        Ok(t) => t,
        Err(e) => {
            return json!({"ambiente": amb, "ok": false, "texto": format!("{nome}: versão baixada, mas a escolha não foi gravada ({}).", e.msg)});
        }
    };
    crate::registro::info(
        "catalogo",
        &format!("{nome}: baixada {} ({}, {}); {}.", versao.rotulo, versao.id, versao.meta["fonte"].as_str().unwrap_or(""), catalogo::resumo_conferencia(&versao)),
    );
    let data = versao.rotulo_tela();
    let texto = if conferida {
        if trocadas.is_empty() {
            format!("{nome}: tabelas de {data} baixadas; as tabelas escolhidas continuam em uso.")
        } else {
            format!("{nome}: tabelas de {data} baixadas e em uso.")
        }
    } else {
        format!("{nome}: tabelas de {data} baixadas, mas com divergência; ficam na lista e não entram em uso.")
    };
    json!({"ambiente": amb, "ok": true, "novidade": true, "conferida": conferida, "versao": versao.id,
        "texto": texto, "conferencia": conferencia})
}

fn refs_ou_baixar<'r>(s: &Sessao, hoje: &str, refs: &'r mut Option<Referencias>, avisar: Avisar) -> &'r Referencias {
    refs.get_or_insert_with(|| referencias(s, hoje, avisar))
}

static TRAVA: Mutex<()> = Mutex::new(());
static GERACAO: AtomicU64 = AtomicU64::new(0);
static ULTIMO: Mutex<Option<Value>> = Mutex::new(None);

/// Baixa as fotografias novas da Receita dos dois ambientes, confere e passa a usar as
/// conferidas. Um ambiente que falhe mantém o que já estava. Só uma atualização por vez: quem
/// pede enquanto outra roda espera e recebe o resultado dela.
pub fn atualizar_tabelas(avisar: Avisar) -> Res<Value> {
    let geracao = GERACAO.load(Ordering::SeqCst);
    let trava = TRAVA.try_lock();
    let _trava = match trava {
        Ok(t) => t,
        Err(_) => {
            avisar(&json!({"etapa": "Outra atualização das tabelas já está em andamento; aguardando o resultado…"}));
            let t = TRAVA.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if GERACAO.load(Ordering::SeqCst) != geracao
                && let Some(v) = ULTIMO.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            {
                return Ok(v);
            }
            t
        }
    };
    let r = executar(avisar);
    if let Ok(v) = &r {
        *ULTIMO.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(v.clone());
    }
    GERACAO.fetch_add(1, Ordering::SeqCst);
    r
}

fn executar(avisar: Avisar) -> Res<Value> {
    let hoje = catalogo::hoje();
    let s = sessao()?;
    let mut refs: Option<Referencias> = None;
    let mut resultado = Vec::new();
    for (amb, base) in CALCULADORAS {
        resultado.push(atualizar_ambiente(&s, amb, base, &hoje, &mut refs, avisar));
    }
    catalogo::podar();
    let novidade = resultado.iter().any(|r| r["novidade"] == true);
    let ultima = json!({
        "em": chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "ambientes": resultado,
    });
    catalogo::gravar_ultima(&ultima);
    for r in &resultado {
        crate::registro::info("catalogo", &format!("Atualização das tabelas: {}", r["texto"].as_str().unwrap_or("")));
    }
    // A escolha foi regravada (nova revisão) por quem baixou algo; avisa mesmo sem novidade,
    // para a tela de quem acompanha mostrar o resultado.
    catalogo::mudou();
    Ok(json!({"novidade": novidade, "ambientes": resultado, "situacao": catalogo::situacao_tabelas()}))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn so_hosts_oficiais_e_https() {
        assert!(host_permitido("https://consumo.tributos.gov.br/servico/x"));
        assert!(host_permitido("https://obs-13277-calc-pro.obsv3.br-df-1.hcs.serpro.gov.br/calculadora-jar.zip"));
        assert!(host_permitido("https://www.gov.br/nfse/a.xlsx"));
        assert!(!host_permitido("http://www.gov.br/nfse/a.xlsx"));
        assert!(!host_permitido("https://hcs.serpro.gov.br.mal.com/x"));
        assert!(!host_permitido("https://.hcs.serpro.gov.br/x"));
        assert!(!host_permitido("https://www.gov.br@mal.com/x"));
        assert!(!host_permitido("https://gov.br/x"));
    }

    #[test]
    fn le_a_faixa_da_resposta() {
        assert_eq!(faixa_de("bytes 100-199/5000"), Some((100, 199, 5000)));
        assert_eq!(faixa_de("bytes */5000"), None);
    }

    #[test]
    fn le_a_pagina_do_cff() {
        let html = r#"<script> var dadosOriginais = [{"Cst":"000","NomeCst":"Tributação integral","ClassificacoesTributarias":[
            {"CodClassTrib":"000001","NomeClassTrib":"Integral","IndNfse":true,"DthIniVig":"2025-05-05T00:00:00","DthFimVig":null},
            {"CodClassTrib":"000002","NomeClassTrib":"Só NF-e","IndNfse":false,"DthIniVig":"2025-05-05T00:00:00","DthFimVig":null},
            {"CodClassTrib":"000003","NomeClassTrib":"Vencida","IndNfse":true,"DthIniVig":"2025-05-05T00:00:00","DthFimVig":"2026-01-01T00:00:00"}]}];
            var outra = 1;</script>"#;
        let c = classificacoes_do_cff(html, "2026-11-18").unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0]["codigo"], "000001");
        assert_eq!(c[0]["cst"], "000");
        assert!(classificacoes_do_cff("<html></html>", "2026-11-18").is_err());
    }

    #[test]
    fn acha_os_anexos_nas_paginas() {
        let pasta = |nomes: &[&str]| {
            let itens: Vec<Value> =
                nomes.iter().map(|n| json!({"@id": format!("https://www.gov.br/nfse/pt-br/x/{n}"), "title": n})).collect();
            json!({"items_total": itens.len(), "items": itens}).to_string()
        };
        let rtc = &pasta(&[
            "anexoviii-correlacaoitemnbsindopcclasstrib_ibscbs_v1-01-00.xlsx",
            "anexo_viii-tabela-correlacao-v01-02-00-20261026.xlsx",
            "anexovii-indop_ibscbs_v1-03-00-nt009.xlsx",
            "anexovii-indop_ibscbs_v1-02-00.xlsx",
            "anexovii-indop_ibscbs_v1-09-00.pdf",
        ]);
        assert!(link_anexo_viii(rtc).unwrap().ends_with("anexo_viii-tabela-correlacao-v01-02-00-20261026.xlsx"));
        assert_eq!(link_anexo_vii(rtc).unwrap(), "https://www.gov.br/nfse/pt-br/x/anexovii-indop_ibscbs_v1-03-00-nt009.xlsx");
        assert_eq!(link_anexo_viii("<p>nada</p>"), None);
        assert_eq!(link_anexo_viii(r#"{"message": "x"}"#), None);
        let atual = &pasta(&["anexo-b-nbs2-lista-servico-nacional-snnfse-v1.01-20260122.xlsx", "anexo-c-indop-ibscbs-snnfse-v1.01.xlsx"]);
        assert!(link_anexo_c(atual).unwrap().ends_with("anexo-c-indop-ibscbs-snnfse-v1.01.xlsx"));
        assert_eq!(rotulo_versao("anexo-c-indop-ibscbs-snnfse-v1.01.xlsx"), "v1.01");
        assert_eq!(rotulo_versao("anexo-a-municipio-ibge-paises-iso2-snnfse-v1.00-20251210.xlsx"), "v1.00");
        assert_eq!(link_anexo_c(rtc), None);
        assert_eq!(rotulo_versao("anexovii-indop_ibscbs_v1-03-00-nt009.xlsx"), "v1.03");
        assert_eq!(rotulo_versao("anexo-c-indop-ibscbs-snnfse-v1-01.xlsx"), "v1.01");
        assert_eq!(rotulo_versao("anexo_viii-tabela-correlacao-v01-02-00-20261026.xlsx"), "v1.02");
    }

    fn fotografia(codigos: &[&str], classes: &[(&str, &str)]) -> Tabelas {
        let sem = Vigencia::default;
        Tabelas {
            indop: Some(codigos.iter().map(|c| Indop { codigo: c.to_string(), tipo: "T".into(), local: "L".into(), vig: sem() }).collect()),
            classtrib: Some(
                classes
                    .iter()
                    .map(|(cst, c)| Classe { cst: cst.to_string(), cst_nome: "N".into(), codigo: c.to_string(), descricao: "D".into(), vig: sem() })
                    .collect(),
            ),
            anexo8: Some(vec![Correl { item: "0101".into(), nbs: "115021000".into(), indop: "100301".into(), cclass: "000001".into(), vig: sem() }]),
        }
    }

    #[test]
    fn confere_com_uma_das_tabelas_publicadas() {
        let refs = Referencias {
            indop: vec![
                ("Anexo C v1.01".into(), ["020101", "030101"].iter().map(|s| s.to_string()).collect()),
                ("Anexo VII v1.03".into(), ["010101", "020101", "030101"].iter().map(|s| s.to_string()).collect()),
            ],
            classtrib: Some(("Conformidade Fácil".into(), [("000".to_string(), "000001".to_string())].into())),
            anexo8: Some(("Anexo VIII v1.02".into(), [("0101".into(), "115021000".into(), "100301".into(), "000002".into())].into())),
            notas: vec![],
        };
        let c = conferir(&fotografia(&["010101", "020101", "030101"], &[("000", "000001")]), &refs, "2026-12-06");
        assert_eq!(c["ok"], true, "{c}");
        assert!(c["indop"]["texto"].as_str().unwrap().contains("Anexo VII"));
        // Anexo VIII diferente é só nota.
        assert_eq!(c["anexo8"]["ok"], true);
        assert!(c["anexo8"]["texto"].as_str().unwrap().contains("1 só na Receita"));
        // Um código a mais: não confere com nenhuma.
        let c = conferir(&fotografia(&["010101", "020101", "030101", "990101"], &[("000", "000001")]), &refs, "2026-12-06");
        assert_eq!(c["ok"], false);
        // cClassTrib diferente do CFF: não confere.
        let c = conferir(&fotografia(&["020101", "030101"], &[("000", "000001"), ("200", "200001")]), &refs, "2026-12-06");
        assert_eq!(c["ok"], false);
        assert_eq!(c["indop"]["ok"], true);
    }

    #[test]
    fn confere_pelo_que_vale_na_data() {
        let mut t = fotografia(&["020101", "030101"], &[("000", "000001")]);
        // Código que só começa amanhã não entra na conferência de hoje.
        t.indop.as_mut().unwrap().push(Indop {
            codigo: "010101".into(),
            tipo: "".into(),
            local: "".into(),
            vig: Vigencia { ini: "2026-12-07".into(), fim: String::new() },
        });
        let refs = Referencias {
            indop: vec![("Anexo C".into(), ["020101", "030101"].iter().map(|s| s.to_string()).collect())],
            classtrib: Some(("CFF".into(), [("000".to_string(), "000001".to_string())].into())),
            ..Default::default()
        };
        assert_eq!(conferir(&t, &refs, "2026-12-06")["ok"], true);
        assert_eq!(conferir(&t, &refs, "2026-12-07")["ok"], false);
    }

    /// Gera configs/indop_anexo_vii.json e configs/tabelas_receita.json com este mesmo
    /// conversor, a partir dos arquivos oficiais baixados: BAIACU_GERAR_TABELAS = pasta com
    /// calculadora-pro.db, calculadora-apr.db e anexo_vii.xlsx; BAIACU_GERAR_SAIDA = pasta configs.
    #[test]
    fn gera_as_tabelas_do_programa_se_pedido() {
        use sha2::{Digest, Sha256};
        let Ok(pasta) = std::env::var("BAIACU_GERAR_TABELAS") else { return };
        let pasta = std::path::PathBuf::from(pasta);
        let saida = std::path::PathBuf::from(std::env::var("BAIACU_GERAR_SAIDA").expect("BAIACU_GERAR_SAIDA"));
        crate::caminhos::definir_raiz(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
        let hoje = "2026-12-06";

        let url_vii = "https://www.gov.br/nfse/pt-br/biblioteca/documentacao-tecnica/rtc/anexovii-indop_ibscbs_v1-03-00-nt009.xlsx";
        let vii = indop_da_planilha(&std::fs::read(pasta.join("anexo_vii.xlsx")).unwrap()).unwrap();
        assert_eq!(vii.len(), 40);
        let arquivo = json!({
            "fonte": url_vii,
            "versao": "v1.03.00 (NT 009)",
            "consultado_em": hoje,
            "operacoes": vii.iter().map(|i| json!({"codigo": i.codigo, "tipo": i.tipo, "local": i.local})).collect::<Vec<_>>(),
        });
        std::fs::write(saida.join("indop_anexo_vii.json"), serde_json::to_vec_pretty(&arquivo).unwrap()).unwrap();
        catalogo::recarregar();

        let e = catalogo::estado_local();
        let fixa = |id: &str| e.versoes.iter().find(|v| v.id == id).cloned().expect(id);
        let refs = Referencias {
            indop: vec![
                ("Anexo C v1.01".into(), fixa("fixa-anexo-c").tabelas.indop.clone().unwrap().into_iter().map(|i| i.codigo).collect()),
                ("Anexo VII v1.03".into(), vii.iter().map(|i| i.codigo.clone()).collect()),
            ],
            classtrib: Some((
                "Conformidade Fácil".into(),
                fixa("fixa-cff").tabelas.classtrib.clone().unwrap().into_iter().map(|c| (c.cst, c.codigo)).collect(),
            )),
            anexo8: Some(("Anexo VIII v1.02".into(), fixa("fixa-anexo-viii").tabelas.anexo8.clone().unwrap().iter().map(chave_correl).collect())),
            notas: vec![],
        };
        let fontes = [
            ("1", "calculadora-pro.db", "https://obs-13277-calc-pro.obsv3.br-df-1.hcs.serpro.gov.br/calculadora-jar.zip", "2026-11-26"),
            ("2", "calculadora-apr.db", "https://obs-13820-calcpr-apr.obsv3.br-df-1.hcs.serpro.gov.br/calculadora-jar.zip", "2026-11-28"),
        ];
        let mut versoes = Vec::new();
        for (amb, nome, url, data_pacote) in fontes {
            let bytes = std::fs::read(pasta.join(nome)).unwrap();
            let lido = ler_banco_baixado(&bytes).unwrap();
            conferir_sanidade(&lido.tabelas, hoje).unwrap();
            let sha = hex::encode(Sha256::digest(&bytes));
            let mut crc = flate2::Crc::new();
            crc.update(&bytes);
            let conferencia = conferir(&lido.tabelas, &refs, hoje);
            assert_eq!(conferencia["ok"], true, "{conferencia}");
            eprintln!("{amb}: {conferencia}");
            let meta = json!({
                "origem": "pacote", "fonte": url, "sha256": sha, "crc32": crc.sum(), "tamanho": bytes.len(),
                "versao_db": lido.versao_db, "data_db": lido.data_db, "data_pacote": data_pacote,
                "baixado_em": format!("{hoje}T12:00:00"), "conferencia": conferencia,
            });
            let v = Versao {
                id: format!("receita-{amb}-{}", &sha[..12]),
                tipo: "receita".into(),
                ambiente: amb.into(),
                rotulo: String::new(),
                meta,
                embutida: true,
                tabelas: lido.tabelas,
            };
            let mut j = v.para_json(None);
            j.as_object_mut().unwrap().remove("rotulo");
            versoes.push(j);
        }
        let arquivo = json!({
            "aviso": "Fotografias do banco da calculadora oficial do IBS/CBS (pacote offline da Receita Federal/Serpro). Geradas pelo teste gera_as_tabelas_do_programa_se_pedido; não edite à mão.",
            "versoes": versoes,
        });
        std::fs::write(saida.join("tabelas_receita.json"), serde_json::to_vec(&arquivo).unwrap()).unwrap();
    }

    #[test]
    fn sanidade_recusa_tabela_estranha() {
        let codigos: Vec<String> = (0..20).map(|i| format!("0101{i:02}")).collect();
        let refs: Vec<&str> = codigos.iter().map(String::as_str).collect();
        let classes: Vec<(String, String)> = (0..40).map(|i| ("000".to_string(), format!("0000{i:02}"))).collect();
        let pares: Vec<(&str, &str)> = classes.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let mut t = fotografia(&refs, &pares);
        t.anexo8 = Some(
            (0..600)
                .map(|i| Correl { item: "0101".into(), nbs: format!("115{i:06}"), indop: "100301".into(), cclass: "000001".into(), vig: Vigencia::default() })
                .collect(),
        );
        assert!(conferir_sanidade(&t, "2026-12-06").is_ok());
        let mut ruim = t.clone();
        ruim.indop.as_mut().unwrap()[0].codigo = "12AB".into();
        assert!(conferir_sanidade(&ruim, "2026-12-06").is_err());
        let mut ruim = t.clone();
        ruim.classtrib.as_mut().unwrap()[0].codigo = "200001".into();
        assert!(conferir_sanidade(&ruim, "2026-12-06").is_err());
        let mut ruim = t.clone();
        ruim.anexo8.as_mut().unwrap().truncate(100);
        assert!(conferir_sanidade(&ruim, "2026-12-06").is_err());
        let mut ruim = t;
        ruim.indop.as_mut().unwrap()[0].vig = Vigencia { ini: "2026-12-07".into(), fim: "2026-01-01".into() };
        assert!(conferir_sanidade(&ruim, "2026-12-06").is_err());
    }
}
