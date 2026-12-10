//! Qual LEIAUTE da DPS vale para uma nota.
//!
//! EM VIGOR: o schema de `[schemas] versao`, em configs/paths.ini — o que a SEFIN valida hoje.
//!
//! NOVO (Reforma Tributária, Nota Técnica 009): o schema de `[schemas] versao_nt009`. Só nele
//! existem a locação de imóveis (códigos de tributação 99.03.xx) e a de bens móveis (99.04.01);
//! por isso uma nota com um desses códigos é SEMPRE montada no leiaute novo. As demais só passam
//! para ele quando `[schemas] nt009_aceito_em` diz que a SEFIN já o aceita no ambiente da nota —
//! até lá saem exatamente como sempre.
//!
//! O cadastro guarda os campos nos caminhos do leiaute em vigor; `para_o_novo` os leva para onde
//! o XSD de homologação de 24/11/2026 os quer: finNFSe, indDest e dest sobem para <infDPS>
//! (indDest é obrigatório ali, logo depois de <toma>); CST e cClassTrib sobem de <gIBSCBS> para
//! <trib>; no comércio exterior, vServMoeda vira vFatura, a DI vira a DUIMP e o RE vira a DU-E.
use std::str::FromStr;

use rust_decimal::{Decimal, RoundingStrategy};
use serde_json::{Value, json};

use crate::erro::{Erro, Res};
use crate::ini::Ini;
use crate::texto::only_digits;
use crate::{validacao, xml};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leiaute {
    EmVigor,
    Novo,
    /// NT 009 completa, ainda provisória: somente prévia de funcionalidades futuras.
    Futuro,
}

/// Locação, cessão onerosa ou arrendamento de bem imóvel (subitem 99.03).
pub fn e_imovel(ctribnac: &str) -> bool {
    only_digits(ctribnac).starts_with("9903")
}

/// Locação de bem móvel (99.04.01).
pub fn e_bem_movel(ctribnac: &str) -> bool {
    only_digits(ctribnac) == "990401"
}

/// Operações condominiais (subitem 99.05).
pub fn e_condominio(ctribnac: &str) -> bool {
    only_digits(ctribnac).starts_with("9905")
}

/// Código de tributação que só existe no leiaute novo.
pub fn so_no_novo(ctribnac: &str) -> bool {
    only_digits(ctribnac).starts_with("9902")
        || e_imovel(ctribnac)
        || e_bem_movel(ctribnac)
        || e_condominio(ctribnac)
}

fn opcao(nome: &str) -> String {
    validacao::paths_ini()
        .map(|(_, ini)| ini.val("schemas", nome, "").trim().to_string())
        .unwrap_or_default()
}

/// A pasta (versão) do schema do leiaute novo.
pub fn versao_do_novo() -> Res<String> {
    let v = opcao("versao_nt009");
    if v.is_empty() {
        return Err(Erro::valor(
            "O leiaute novo da NFS-e (Nota Técnica 009) não está configurado: falta [schemas] versao_nt009 em \
             configs/paths.ini.",
        ));
    }
    Ok(v)
}

/// O atributo `versao` da DPS no leiaute novo (`[schemas] versao_dps_nt009`, ex.: 1.02). Vazio:
/// fica o da config da nota (`[schemas] versao`).
pub fn versao_dps_do_novo() -> String {
    opcao("versao_dps_nt009")
}

pub fn versao_do_futuro() -> Res<String> {
    let v = opcao("versao_nt009_futuro");
    if v.is_empty() {
        return Err(Erro::valor(
            "Falta [schemas] versao_nt009_futuro para a prévia da NT 009 completa.",
        ));
    }
    Ok(v)
}

/// Liberados 99.02 a 99.04. O XSD de 24/11/2026 já traz o grupo de condomínios, mas a montagem
/// do 99.05 ainda é a prévia da especificação provisória: segue sem transmissão.
pub fn transmissao_liberada(ctribnac: &str, ambiente: &str) -> bool {
    !e_condominio(ctribnac) && aceito_pela_sefin(ambiente)
}

/// A SEFIN já aceita o leiaute novo neste ambiente ("1" produção, "2" homologação)? Vale o que a
/// própria SEFIN mostrou (`lembrar_aceito`); sem isso, `[schemas] nt009_aceito_em`.
pub fn aceito_pela_sefin(ambiente: &str) -> bool {
    if let Some(novo) = aceito_observado(ambiente) {
        return novo;
    }
    match opcao("nt009_aceito_em").to_lowercase().as_str() {
        "ambos" => true,
        "homologacao" | "homologação" => ambiente.trim() == "2",
        "producao" | "produção" => ambiente.trim() == "1",
        _ => false,
    }
}

// --------------------------------------------------------------------------------------------- //
// Virada de leiaute pela própria SEFIN
// --------------------------------------------------------------------------------------------- //
// Na virada (prevista para 07/12/2026 em produção), a SEFIN passa a recusar o leiaute anterior com
// E1235 ("falha no esquema XML"), apontando o elemento que esperava. Essa recusa prova que a DPS
// não foi processada e diz qual leiaute ela quer: o Baiacu grava isso no banco (é da instalação
// inteira, inclusive dos computadores no modo cliente) e passa a montar as notas nele. Se a SEFIN
// voltar atrás, a recusa ao contrário traz o leiaute anterior de volta.

fn chave_observada(ambiente: &str) -> String {
    format!("sefin_leiaute_aceito_{}", ambiente.trim())
}

/// O que a SEFIN mostrou aceitar neste ambiente: Some(true) = leiaute novo, Some(false) = o em
/// vigor, None = nada observado (ou banco fechado).
fn aceito_observado(ambiente: &str) -> Option<bool> {
    let texto = crate::banco::get_meta(&chave_observada(ambiente)).ok()?;
    let valor: Value = serde_json::from_str(&texto).ok()?;
    match valor["leiaute"].as_str()? {
        "novo" => Some(true),
        "em_vigor" => Some(false),
        _ => None,
    }
}

/// Grava o leiaute que a SEFIN mostrou aceitar no ambiente.
pub fn lembrar_aceito(ambiente: &str, novo: bool) -> Res<()> {
    crate::banco::set_meta(
        &chave_observada(ambiente),
        &json!({
            "leiaute": if novo { "novo" } else { "em_vigor" },
            "desde": chrono::Local::now().to_rfc3339(),
        })
        .to_string(),
    )
}

/// Os nomes entre aspas simples num trecho da mensagem do .NET (sem os namespaces).
fn nomes_entre_aspas(trecho: &str) -> Vec<&str> {
    trecho
        .split('\'')
        .skip(1)
        .step_by(2)
        .filter(|nome| !nome.contains(':') && !nome.contains('/') && !nome.is_empty())
        .collect()
}

/// O elemento filho recusado em <infDPS> e os elementos que a SEFIN esperava no lugar dele, numa
/// mensagem de E1235 (em inglês ou em português, como o .NET da SEFIN escreve).
fn elementos_recusados(texto: &str) -> Option<(String, Vec<String>)> {
    if !texto.contains("'infDPS'") {
        return None;
    }
    let invalido = ["invalid child element '", "elemento filho inválido '"]
        .iter()
        .find_map(|marca| texto.split_once(marca))
        .and_then(|(_, resto)| resto.split('\'').next())?
        .to_string();
    let esperados = [
        "List of possible elements expected:",
        "Lista de possíveis elementos esperados:",
    ]
    .iter()
    .find_map(|marca| texto.split_once(marca))
    .map(|(_, resto)| nomes_entre_aspas(resto).into_iter().map(str::to_string).collect())
    .unwrap_or_default();
    Some((invalido, esperados))
}

/// Numa recusa da SEFIN, o leiaute que ela está pedindo, quando a recusa é só a de leiaute: E1235
/// em <infDPS> que espera `finNFSe`/`indDest` (quer o novo) ou que recusa esses campos (quer o em
/// vigor). `novo_enviado`: a DPS recusada estava no leiaute novo. Outras recusas: None.
pub fn leiaute_pedido_pela_sefin(novo_enviado: bool, corpo: &Value) -> Option<bool> {
    let erros = corpo["erros"].as_array().or_else(|| corpo["Erros"].as_array())?;
    for erro in erros {
        let codigo = erro["Codigo"].as_str().or_else(|| erro["codigo"].as_str()).unwrap_or("");
        if codigo != "E1235" {
            continue;
        }
        let texto = ["Descricao", "Complemento", "descricao", "complemento"]
            .iter()
            .filter_map(|campo| erro[*campo].as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let Some((invalido, esperados)) = elementos_recusados(&texto) else {
            continue;
        };
        let do_novo = |nome: &str| matches!(nome, "finNFSe" | "indDest");
        if !novo_enviado && esperados.iter().any(|e| do_novo(e)) {
            return Some(true);
        }
        if novo_enviado && (do_novo(&invalido) || invalido == "dest") {
            return Some(false);
        }
    }
    None
}

/// O que dizer quando a nota só existe no leiaute novo e a SEFIN ainda não o aceita no ambiente.
pub fn recusa(ambiente: &str) -> String {
    format!(
        "Esta nota usa o leiaute novo da NFS-e (Nota Técnica 009), que a SEFIN ainda não aceita em {}. \
         Ela pode ser pré-visualizada, mas não transmitida. Quando a SEFIN liberar, ajuste \
         [schemas] nt009_aceito_em em configs/paths.ini.",
        if ambiente.trim() == "1" {
            "Produção"
        } else {
            "Homologação"
        }
    )
}

/// O leiaute em que a nota desta config final é montada.
pub fn da_config(cfg: &Ini) -> Leiaute {
    let codigo = cfg.val("serv.cServ", "cTribNac", "");
    if e_condominio(&codigo) {
        Leiaute::Futuro
    } else if so_no_novo(&codigo) || aceito_pela_sefin(&cfg.val("dps", "tpAmb", "")) {
        Leiaute::Novo
    } else {
        Leiaute::EmVigor
    }
}

/// Distingue o leiaute em vigor, o novo oficial e a prévia da NT 009 completa: a prévia é a do
/// condomínio (99.05); o novo tem finNFSe em <infDPS>.
pub fn do_xml(xml_bytes: &[u8]) -> Leiaute {
    xml::ler(xml_bytes)
        .ok()
        .and_then(|raiz| {
            raiz.achar("infDPS").map(|inf| {
                let codigo = inf
                    .achar_caminho(&["serv", "cServ", "cTribNac"])
                    .map(|c| c.texto_inicial())
                    .unwrap_or_default();
                if e_condominio(&codigo) {
                    Leiaute::Futuro
                } else if inf.achar("finNFSe").is_some() {
                    Leiaute::Novo
                } else {
                    Leiaute::EmVigor
                }
            })
        })
        .unwrap_or(Leiaute::EmVigor)
}

/// A DPS deste XML (a própria DPS ou a que vem dentro da NFS-e) está no leiaute novo? None: o XML
/// não abre ou não tem DPS. O novo é o que traz finNFSe ou indDest em <infDPS>.
pub fn dps_no_novo(xml_bytes: &[u8]) -> Option<bool> {
    let raiz = xml::ler(xml_bytes).ok()?;
    let inf = raiz.todos().into_iter().find(|e| e.nome == "infDPS")?;
    Some(inf.achar("finNFSe").is_some() || inf.achar("indDest").is_some())
}

/// Adaptação à especificação completa ainda não implantada, somente para prévia.
pub fn para_o_futuro(cfg: &Ini) -> Ini {
    let mut novo = Ini::novo();
    for secao in cfg.secoes() {
        let destino = match secao.strip_prefix("IBSCBS.dest") {
            Some(resto) if resto.is_empty() || resto.starts_with('.') => format!("dest{resto}"),
            _ => secao.to_string(),
        };
        novo.garantir_secao(&destino);
        for (opcao, valor) in cfg.itens(secao) {
            let onde = match (secao, opcao) {
                ("IBSCBS", "finNFSe" | "indDest") => "dps",
                ("IBSCBS.valores.trib.gIBSCBS", "CST" | "cClassTrib") => "IBSCBS.valores.trib",
                _ => destino.as_str(),
            };
            novo.por(onde, opcao, valor);
        }
    }
    // Obrigatórios em <infDPS> no leiaute novo, com ou sem o grupo IBS/CBS.
    for (opcao, padrao) in [("finNFSe", "0"), ("indDest", "0")] {
        if novo.val("dps", opcao, "").trim().is_empty() {
            novo.por("dps", opcao, padrao);
        }
    }
    novo
}

/// Adaptação ao XSD oficial PRODREST de 24/11/2026, sem alterar o cadastro armazenado.
pub fn para_o_novo(cfg: &Ini) -> Res<Ini> {
    let mut novo = Ini::novo();
    for secao in cfg.secoes() {
        if (secao.starts_with("valores.vDedRed.documentos")
            || secao.starts_with("IBSCBS.valores.gReeRepRes"))
            && !cfg.itens(secao).is_empty()
        {
            // O leiaute antigo não informa necessariamente vTotDoc. Inventá-lo mudaria a base.
            return Err(Erro::valor(
                "NT 009: recadastre os documentos de dedução/reembolso em valores.vAjusteBC.documentos.docAjusteBC, com vTotDoc e vAjusteAplic. Os valores antigos foram preservados.",
            ));
        }
        // O destinatário (e o endereço dele) sai de <IBSCBS> e vai para <infDPS>.
        let destino = match secao.strip_prefix("IBSCBS.dest") {
            Some(resto) if resto.is_empty() || resto.starts_with('.') => format!("dest{resto}"),
            _ => secao.to_string(),
        };
        for (opcao, valor) in cfg.itens(secao) {
            let (onde, nome) = match (secao, opcao) {
                ("IBSCBS", "finNFSe" | "indDest") => ("dps", opcao),
                ("IBSCBS.valores.trib.gIBSCBS", "CST" | "cClassTrib") => {
                    ("IBSCBS.valores.trib", opcao)
                }
                ("valores.vDedRed", "pDR") => ("valores.vAjusteBC", "pAjusteBCISSQN"),
                ("valores.vDedRed", "vDR") => ("valores.vAjusteBC", "vAjusteBCISSQN"),
                ("serv.comExt", "vServMoeda") => ("serv.comExt", "vFatura"),
                ("serv.comExt", "nDI") => ("serv.comExt", conferir_documento(valor, "nDUIMP")?),
                ("serv.comExt", "nRE") => ("serv.comExt", conferir_documento(valor, "nDUE")?),
                _ => (destino.as_str(), opcao),
            };
            novo.por(onde, nome, valor);
        }
    }
    // Obrigatórios em <infDPS>, com ou sem o grupo IBS/CBS.
    for (opcao, padrao) in [("finNFSe", "0"), ("indDest", "0")] {
        if novo.val("dps", opcao, "").trim().is_empty() {
            novo.por("dps", opcao, padrao);
        }
    }
    // A versão do leiaute novo (1.02 desde 08/12/2026 na homologação), e não a do em vigor.
    let versao = versao_dps_do_novo();
    if !versao.is_empty() {
        novo.por("dps", "versao", &versao);
    }
    Ok(novo)
}

/// No XSD de 24/11/2026, o número da DI deu lugar ao da DUIMP (15 caracteres) e o do RE ao da
/// DU-E (14). Um número antigo, de outro tamanho, não vale no campo novo.
fn conferir_documento(valor: &str, campo: &'static str) -> Res<&'static str> {
    let (tamanho, nome) = match campo {
        "nDUIMP" => (15, "da Declaração Única de Importação (DUIMP)"),
        _ => (14, "da Declaração Única de Exportação (DU-E)"),
    };
    if !valor.trim().is_empty() && valor.trim().chars().count() != tamanho {
        return Err(Erro::valor(format!(
            "Comércio exterior: a SEFIN agora pede o número {nome}, com {tamanho} caracteres, no lugar da DI ou do RE. Corrija o número no cadastro do serviço."
        )));
    }
    Ok(campo)
}

fn decimal(v: &str) -> Option<Decimal> {
    Decimal::from_str(v.trim()).ok()
}

fn duas_casas(v: Decimal) -> String {
    format!(
        "{:.2}",
        v.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
    )
}

/// O valor total (de todos os coproprietários) que corresponde à parte desta nota: vale para o
/// aluguel e para os descontos. A SEFIN exige `parte = pCopropriedade × total`, com half-even
/// e tolerância de um centavo no release 1 oficial.
pub fn total_da_operacao(v_serv: &str, p_copropriedade: &str) -> Res<String> {
    let (Some(valor), Some(p)) = (decimal(v_serv), decimal(p_copropriedade)) else {
        return Err(Erro::valor(
            "Locação: informe o valor do serviço e o percentual de copropriedade.",
        ));
    };
    if !percentual_copropriedade_valido(p_copropriedade) {
        return Err(Erro::valor(
            "Locação: a copropriedade deve estar entre 0 e 100%, com até duas casas decimais.",
        ));
    }
    if p == Decimal::ZERO {
        return Err(Erro::valor(
            "Locação: 0% pode ser cadastrado, mas não permite calcular o total do aluguel a partir do valor da nota. Para esta emissão, informe a participação do locador maior que zero.",
        ));
    }
    let total = (valor * Decimal::ONE_HUNDRED / p)
        .round_dp_with_strategy(2, RoundingStrategy::MidpointNearestEven);
    let parte = (total * p / Decimal::ONE_HUNDRED)
        .round_dp_with_strategy(2, RoundingStrategy::MidpointNearestEven);
    // LEIAUTE DPS_NFS-e 1.01 (20/10): half-even com tolerância de um centavo.
    if (parte - valor).abs() > Decimal::new(1, 2) {
        return Err(Erro::valor(format!(
            "Locação: com {}% de copropriedade, o valor R$ {} não corresponde a um total de aluguel exato em centavos \
             (a SEFIN exige valor da nota = total × percentual). Ajuste o valor em um centavo.",
            p.normalize(),
            duas_casas(valor)
        )));
    }
    Ok(duas_casas(total))
}

/// Domínio de pCopropriedade no Anexo I PRODREST e no tipo TSDec3V2 (NT 009 release 1).
pub fn percentual_copropriedade_valido(v: &str) -> bool {
    let texto = v.trim().replace(',', ".");
    let (inteiro, fracao) = match texto.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (texto.as_str(), None),
    };
    if inteiro.is_empty()
        || !inteiro.bytes().all(|b| b.is_ascii_digit())
        || fracao
            .is_some_and(|f| f.is_empty() || f.len() > 2 || !f.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    decimal(&texto).is_some_and(|p| p >= Decimal::ZERO && p <= Decimal::ONE_HUNDRED)
}

/// Põe na config final da locação o que não vem do cadastro do serviço: no imóvel, o total da
/// operação (sai do valor da nota). Sem efeito nas outras notas.
pub fn completar_locacao(cfg: &mut Ini) -> Res<()> {
    let codigo = cfg.val("serv.cServ", "cTribNac", "");
    // cAtvSN pertence a uma evolução posterior: não existe no XSD do release 1.
    if !e_imovel(&codigo) {
        return Ok(());
    }
    let secao = "IBSCBS.imovel.gLocacao";
    let p = cfg.val(secao, "pCopropriedade", "100.00");
    let total = total_da_operacao(&cfg.val("valores.vServPrest", "vServ", ""), &p)?;
    cfg.por(
        secao,
        "pCopropriedade",
        &duas_casas(decimal(&p).unwrap_or(Decimal::ONE_HUNDRED)),
    );
    cfg.por(secao, "vTotOper", &total);
    let total_decimal = decimal(&total).ok_or_else(|| Erro::valor("Total da locação inválido."))?;
    let mut soma_ajustes = Decimal::ZERO;
    for s in cfg.secoes() {
        if s.starts_with("IBSCBS.imovel.gUnidImob.")
            && s.contains(".gAjusteBCLocImoveis.")
            && let Some(v) = cfg.obter(s, "vAjusteBCLocImoveis")
        {
            let ajuste =
                decimal(v).ok_or_else(|| Erro::valor("Valor do ajuste da locação inválido."))?;
            if ajuste < Decimal::ZERO || ajuste > total_decimal {
                return Err(Erro::valor(
                    "Locação: cada ajuste da base deve estar entre zero e o valor total da operação (E0966).",
                ));
            }
            soma_ajustes += ajuste;
        }
    }
    if soma_ajustes > total_decimal {
        return Err(Erro::valor(
            "Locação: a soma dos ajustes da base excede o valor total da operação (E1547).",
        ));
    }
    // Os descontos da nota também são a PARTE do coproprietário: a SEFIN quer o total deles.
    for (parte, total) in [
        ("vDescIncond", "vDescIncondTot"),
        ("vDescCond", "vDescCondTot"),
    ] {
        let v = cfg.val("valores.vDescCondIncond", parte, "");
        if !v.trim().is_empty() {
            cfg.por(secao, total, &total_da_operacao(&v, &p)?);
        }
    }
    Ok(())
}
