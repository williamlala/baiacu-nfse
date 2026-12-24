//! Leitura dos campos da DANFSe, portada da BrazilFiscalReport local (LGPL-3.0).
use std::collections::HashMap;
use std::sync::OnceLock;

use roxmltree::{Document, Node};
use serde_json::{Value, json};

use crate::erro::{Erro, Res};

type No<'a, 'i> = Option<Node<'a, 'i>>;
const NS: &str = "http://www.sped.fazenda.gov.br/nfse";

pub fn dominios() -> &'static Value {
    static D: OnceLock<Value> = OnceLock::new();
    D.get_or_init(|| {
        serde_json::from_str(include_str!("../recursos/danfse/dominios.json"))
            .unwrap_or(Value::Null)
    })
}

fn filho<'a, 'i>(n: No<'a, 'i>, tag: &str) -> No<'a, 'i> {
    n.and_then(|n| {
        n.children().find(|e| {
            e.is_element() && e.tag_name().name() == tag && e.tag_name().namespace() == Some(NS)
        })
    })
}

fn achar<'a, 'i>(n: No<'a, 'i>, tag: &str) -> No<'a, 'i> {
    n.and_then(|n| {
        n.descendants().skip(1).find(|e| {
            e.is_element() && e.tag_name().name() == tag && e.tag_name().namespace() == Some(NS)
        })
    })
}

fn filhos<'a, 'i>(n: No<'a, 'i>, tag: &str) -> Vec<Node<'a, 'i>> {
    n.map(|n| {
        n.children()
            .filter(|e| {
                e.is_element()
                    && e.tag_name().name() == tag
                    && e.tag_name().namespace() == Some(NS)
            })
            .collect()
    })
    .unwrap_or_default()
}

fn t(n: No<'_, '_>, tag: &str) -> String {
    achar(n, tag)
        .and_then(|e| e.text())
        .unwrap_or("")
        .to_string()
}

fn um<'a>(xs: &[&'a str]) -> &'a str {
    xs.iter().copied().find(|x| !x.is_empty()).unwrap_or("")
}

fn ou(x: &str) -> String {
    if x.is_empty() { "-".into() } else { x.into() }
}

fn juntos(xs: &[&str]) -> String {
    ou(&xs
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" / "))
}

fn reticencias(s: &str, limite: usize) -> String {
    if s.chars().count() > limite {
        format!("{}...", s.chars().take(limite).collect::<String>())
    } else {
        s.into()
    }
}

pub(crate) fn dominio(nome: &str, valor: &str, padrao: &str) -> String {
    dominios()[nome][valor].as_str().unwrap_or(padrao).into()
}

pub(crate) fn moeda(v: &str) -> String {
    if v.is_empty() {
        "-".into()
    } else {
        format!("R$ {}", numero(v))
    }
}

pub(crate) fn percentual(v: &str) -> String {
    if v.is_empty() {
        "-".into()
    } else {
        format!("{}%", numero(v))
    }
}

pub(crate) fn numero(v: &str) -> String {
    v.parse::<f64>()
        .map(|n| {
            if n == 0.0 {
                if n.is_sign_negative() {
                    "-0,00".into()
                } else {
                    "0,00".into()
                }
            } else {
                crate::texto::fmt_money_br_num(n)
            }
        })
        .unwrap_or_default()
}

fn soma(xs: &[&str]) -> String {
    if xs.iter().all(|x| x.is_empty()) {
        "-".into()
    } else {
        moeda(
            &xs.iter()
                .map(|x| x.parse::<f64>().unwrap_or(0.0))
                .sum::<f64>()
                .to_string(),
        )
    }
}

/// Soma mostrada sem o sinal (NT 008 v1.03: os ajustes da base do IBS/CBS podem dar negativo por
/// causa do comércio exterior, mas o DANFSe mostra o valor sem sinal).
fn soma_sem_sinal(xs: &[&str]) -> String {
    if xs.iter().all(|x| x.is_empty()) {
        "-".into()
    } else {
        moeda(
            &xs.iter()
                .map(|x| x.parse::<f64>().unwrap_or(0.0))
                .sum::<f64>()
                .abs()
                .to_string(),
        )
    }
}

/// Endereço de imóvel como a NT pede: "logradouro, número, complemento, bairro, CEP nn.nnn-nnn".
fn endereco_com_cep(n: No<'_, '_>) -> String {
    let mut partes: Vec<String> = [t(n, "xLgr"), t(n, "nro"), t(n, "xCpl"), t(n, "xBairro")]
        .into_iter()
        .filter(|x| !x.trim().is_empty())
        .collect();
    let c = t(n, "CEP");
    if !c.is_empty() {
        partes.push(format!("CEP {}", cep(&c)));
    }
    partes.join(", ")
}

/// Unidades do imóvel: no leiaute 1.02 cada uma é um gUnidImob; nos anteriores o próprio grupo.
fn unidades<'a, 'i>(imovel: No<'a, 'i>) -> Vec<Node<'a, 'i>> {
    let u = filhos(imovel, "gUnidImob");
    if u.is_empty() {
        imovel.into_iter().collect()
    } else {
        u
    }
}

pub(crate) fn documento(v: &str) -> String {
    let doc = crate::texto::only_doc(v);
    if doc.len() == 14 && doc.chars().any(|c| c.is_ascii_alphabetic()) {
        return crate::texto::format_documento(&doc);
    }
    let mut dig = crate::texto::only_digits(v);
    if dig.is_empty() {
        return String::new();
    }
    let alvo = if dig.len() > 11 { 14 } else { 11 };
    dig.truncate(alvo);
    crate::texto::format_documento(&format!("{dig:0>alvo$}"))
}

pub(crate) fn telefone(v: &str) -> String {
    match phonenumber::parse(Some(phonenumber::country::BR), v) {
        Ok(n) => {
            let modo = if n.country().id() == Some(phonenumber::country::BR) {
                phonenumber::Mode::National
            } else {
                phonenumber::Mode::International
            };
            n.format().mode(modo).to_string()
        }
        Err(_) => v.into(),
    }
}

pub(crate) fn uf(c: &str) -> &'static str {
    match c.get(..2).unwrap_or("") {
        "11" => "RO",
        "12" => "AC",
        "13" => "AM",
        "14" => "RR",
        "15" => "PA",
        "16" => "AP",
        "17" => "TO",
        "21" => "MA",
        "22" => "PI",
        "23" => "CE",
        "24" => "RN",
        "25" => "PB",
        "26" => "PE",
        "27" => "AL",
        "28" => "SE",
        "29" => "BA",
        "31" => "MG",
        "32" => "ES",
        "33" => "RJ",
        "35" => "SP",
        "41" => "PR",
        "42" => "SC",
        "43" => "RS",
        "50" => "MS",
        "51" => "MT",
        "52" => "GO",
        "53" => "DF",
        _ => "",
    }
}

pub(crate) fn municipio(c: &str) -> (&str, &str) {
    static M: OnceLock<HashMap<&'static str, (&'static str, &'static str)>> = OnceLock::new();
    let tabela = M.get_or_init(|| {
        include_str!("../recursos/danfse/municipios.csv")
            .lines()
            .filter_map(|l| {
                let mut p = l.split(';');
                Some((p.next()?, (p.next()?, p.next()?)))
            })
            .collect()
    });
    tabela.get(c.trim()).copied().unwrap_or(("", ""))
}

/// Prepara os catálogos fixos sem ler dados de clientes ou notas.
pub fn aquecer() {
    dominios();
    municipio("");
}

pub(crate) fn cep(c: &str) -> String {
    let d = crate::texto::only_digits(c);
    if d.len() == 8 {
        format!("{}.{}-{}", &d[..2], &d[2..5], &d[5..])
    } else {
        c.into()
    }
}

fn endereco(n: No<'_, '_>) -> String {
    [t(n, "xLgr"), t(n, "nro"), t(n, "xCpl"), t(n, "xBairro")]
        .into_iter()
        .filter(|x| !x.trim().is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

fn pessoa(n: No<'_, '_>, inscricao: bool) -> Value {
    if n.is_none() {
        return Value::Null;
    }
    let cmun = t(n, "cMun");
    let (nome, estado) = municipio(&cmun);
    let cidade = juntos(&[
        um(&[nome, &t(n, "xMun"), &t(n, "xCidade")]),
        um(&[estado, uf(&cmun), &t(n, "UF"), &t(n, "xEstProvReg")]),
    ]);
    let postal = t(n, "cEndPost");
    let ibge_cep = if postal.is_empty() {
        juntos(&[&cmun, &cep(&t(n, "CEP"))])
    } else {
        format!("{postal} (ext)")
    };
    let mut p = json!({
        "id": ou(um(&[&documento(&t(n,"CNPJ")), &documento(&t(n,"CPF")), &t(n,"NIF")])),
        "phone": ou(&telefone(&t(n,"fone"))), "name": ou(&reticencias(&t(n,"xNome"),77)),
        "email": ou(&t(n,"email")), "address": ou(&reticencias(&endereco(n),77)), "city": cidade, "ibge_cep": ibge_cep,
    });
    if inscricao {
        p["municipal_registration"] = json!(ou(&t(n, "IM")));
    }
    p
}

fn data(v: &str) -> (String, String) {
    let inicio: String = v.chars().take(10).collect();
    (
        inicio.split('-').rev().collect::<Vec<_>>().join("/"),
        v.chars().skip(11).take(8).collect(),
    )
}

pub fn ler(xml: &[u8]) -> Res<Value> {
    let texto = std::str::from_utf8(xml).map_err(|e| Erro::valor(e.to_string()))?;
    let doc = Document::parse(texto).map_err(|e| Erro::valor(e.to_string()))?;
    let raiz = Some(doc.root_element());
    let inf = achar(raiz, "infNFSe");
    let dps = achar(raiz, "DPS");
    if inf.is_none() || dps.is_none() {
        return Err(Erro::valor(
            "XML inválido para o DANFSe: os grupos NFSe/infNFSe e NFSe/infNFSe/DPS são obrigatórios.",
        ));
    }
    let infd = achar(dps, "infDPS");
    let emit = achar(raiz, "emit");
    let prest = achar(dps, "prest");
    let reg = achar(prest, "regTrib");
    let serv = achar(dps, "serv");
    let val = filho(inf, "valores");
    let ibsd = filho(infd, "IBSCBS");
    let ibsn = filho(inf, "IBSCBS");
    let tribmun = achar(dps, "tribMun");
    let tpemit = t(dps, "tpEmit");
    let fb = if tpemit.is_empty() || tpemit == "1" {
        emit
    } else {
        None
    };
    let prest_end = achar(prest, "end");
    let end = prest_end.or_else(|| {
        if fb.is_some() {
            achar(emit, "enderNac")
        } else {
            None
        }
    });
    let cmun = t(end, "cMun");
    let (munnome, munuf) = municipio(&cmun);
    let mun = um(&[
        munnome,
        &t(end, "xMun"),
        &t(end, "xCidade"),
        &t(inf, "xLocEmi"),
    ])
    .to_string();
    let estado = um(&[munuf, uf(&cmun), &t(end, "UF"), &t(fb, "UF")]).to_string();
    let postal = t(end, "cEndPost");
    let ibge_cep = if prest_end.is_some() && !postal.is_empty() {
        format!("{postal} (ext)")
    } else {
        juntos(&[&cmun, &cep(&t(end, "CEP"))])
    };
    let compet = t(dps, "dCompet");
    let (compet_fmt, _) = data(&compet);
    let (dt_nfse, hr_nfse) = data(&t(inf, "dhProc"));
    let (dt_dps, hr_dps) = data(&t(dps, "dhEmi"));
    let nacional = t(serv, "cTribNac");
    // NT 008 v1.03, item 3: as operações que só existem no leiaute novo (99.02 a 99.05) usam o
    // DANFSe Especial, sem ISSQN.
    let especial = crate::leiaute::so_no_novo(&nacional);
    let nacional_format = if nacional.len() >= 6 {
        format!("{}.{}.{}", &nacional[..2], &nacional[2..4], &nacional[4..])
    } else {
        nacional.clone()
    };
    let nbs = t(serv, "cNBS");
    let nbs_format = if nbs.len() == 9 {
        format!("{}.{}.{}.{}", &nbs[..1], &nbs[1..5], &nbs[5..7], &nbs[7..])
    } else {
        nbs
    };
    let bm = achar(dps, "BM");
    let p_red = t(bm, "pRedBCBM");
    let v_red = t(bm, "vRedBCBM");
    let beneficio = match t(val, "tpBM").as_str() {
        "1" => "Isenção".into(),
        "2" if !p_red.is_empty() => format!("Redução da BC em {}%", numero(&p_red)),
        "3" if !v_red.is_empty() => format!("Redução da BC em R$ {}", numero(&v_red)),
        "2" | "3" => "Redução da Base de Cálculo".into(),
        "4" => "Alíquota Diferenciada".into(),
        _ => "-".into(),
    };
    // Total de Ajustes (Deduções/Reduções) do ISSQN, NT 008 v1.03.01 (15/12/2026):
    // vAjusteBCISSQN (DPS) + vCalcAjusteBCISSQN (NFS-e). O ajuste do IBS/CBS não entra mais.
    // Nota do leiaute anterior (vDR/vCalcDR): a dedução da DPS ou, sem ela, a calculada.
    let ajuste_iss_dps = t(achar(dps, "vAjusteBC"), "vAjusteBCISSQN");
    let ajuste_iss_calc = t(val, "vCalcAjusteBCISSQN");
    let total_ajustes_iss = if ajuste_iss_dps.is_empty() && ajuste_iss_calc.is_empty() {
        soma(&[um(&[&t(achar(dps, "vDedRed"), "vDR"), &t(val, "vCalcDR")])])
    } else {
        soma(&[&ajuste_iss_dps, &ajuste_iss_calc])
    };
    let ree = um(&[&t(ibsn, "vCalcAjusteBCIBSCBS"), &t(ibsn, "vCalcReeRepRes")]).to_string();
    let ajuste_imovel = t(ibsn, "vCalcAjusteBCLocImoveis");
    let iss = t(val, "vISSQN");
    let vserv = t(dps, "vServ");
    let inc = t(dps, "vDescIncond");
    let cond = t(dps, "vDescCond");
    let status = t(inf, "cStat");
    let fin = um(&[&t(dps, "finNFSe"), &t(ibsd, "finNFSe")]).to_string();
    let amb = t(dps, "tpAmb");
    let mut dados = json!({
        "environment": amb, "key_nfse": inf.and_then(|n|n.attribute("Id")).unwrap_or("").chars().skip(3).collect::<String>(),
        "nfse_number":t(inf,"nNFSe"),"compet":compet,"compet_fmt":compet_fmt,"dt_nfse":dt_nfse,"hr_nfse":hr_nfse,"dt_dps":dt_dps,"hr_dps":hr_dps,
        "dps_number":t(dps,"nDPS"),"dps_serie":t(dps,"serie"),
        "header": {"city": if nacional.starts_with("99") {String::new()} else {juntos(&[&t(inf,"xLocEmi"),&t(emit,"UF")])},
            "amb_ger":ou(&dominio("AMB_GER",&t(inf,"ambGer"),&t(inf,"ambGer"))),"tp_amb":ou(&dominio("TP_AMB",&amb,&amb))},
        "emitter_type":dominio("TP_EMIT",&tpemit,"-"),"status":ou(&reticencias(&dominio("C_STAT",&status,&status),37)),"purpose":ou(&reticencias(&dominio("FIN_NFSE",&fin,&fin),37)),
        "issuer": {
            "id":ou(um(&[&documento(&t(prest,"CNPJ")),&documento(&t(prest,"CPF")),&t(prest,"NIF"),&documento(&t(fb,"CNPJ")),&documento(&t(fb,"CPF"))])),
            "municipal_registration":ou(um(&[&t(prest,"IM"),&t(fb,"IM")])),"phone":ou(&telefone(um(&[&t(prest,"fone"),&t(fb,"fone")]))),
            "name":ou(&reticencias(um(&[&t(prest,"xNome"),&t(fb,"xNome")]),77)),"email":ou(um(&[&t(prest,"email"),&t(fb,"email")])),
            "address":ou(&reticencias(&endereco(end),77)),"city":juntos(&[&mun,&estado]),"ibge_cep":ibge_cep,
            "simples":reticencias(&dominio("SIMPLES_OP",&t(reg,"opSimpNac"),"-"),37),"tax_regim":ou(&reticencias(&dominio("REG_AP_TRIB_SN",&t(reg,"regApTribSN"),""),77)),
            "reg_ibscbs":ou(&reticencias(&dominio("REG_AP_IBSCBS_SN",&t(reg,"regApIBSCBSSN"),&t(reg,"regApIBSCBSSN")),37)),
        },
        "service":{"tax_code":juntos(&[&nacional_format,&t(serv,"cTribMun")]),"nbs":ou(&nbs_format),
            "place_of_provision":juntos(&[&t(inf,"xLocPrestacao"),uf(&t(serv,"cLocPrestacao")),um(&[&t(serv,"cPaisPrestacao"),"BR"])]),
            "tax_code_description":reticencias(um(&[&t(inf,"xTribMun"),&t(inf,"xTribNac")]),167),"description":ou(&reticencias(&t(serv,"xDescServ"),1297)),
            "nac_code":ou(&nacional_format),"nac_desc":ou(&reticencias(&t(inf,"xTribNac"),77)),"nbs_desc":ou(&reticencias(&t(inf,"xNBS"),77)),
            "atv_sn":reticencias(&dominio("C_ATV_SN",&t(serv,"cAtvSN"),&t(serv,"cAtvSN")),167)},
        "municipal_taxes":{
            "suppressed":tribmun.is_none(),"issqn_tax":dominio("TRIB_ISSQN",&t(dps,"tribISSQN"),"-"),
            "city":juntos(&[&t(inf,"xLocIncid"),uf(&t(inf,"cLocIncid")),um(&[&t(dps,"cPaisResult"),"BR"])]),
            "special_tax_regim":dominio("REG_ESP_TRIB",&t(reg,"regEspTrib"),"-"),"immunity_type":ou(&reticencias(&dominio("TP_IMUNIDADE",&t(dps,"tpImunidade"),&t(dps,"tpImunidade")),37)),
            "suspension_issqn":"-","suspension_number":"-","municipal_benefit":reticencias(&beneficio,37),"municipal_benefit_math":moeda(um(&[&t(val,"vCalcBM"),&v_red])),
            "deduct_reduc_amount":total_ajustes_iss,"discount_unconditioned":"-","calculation_basis":moeda(&t(val,"vBC")),"aliq_applied":percentual(&t(val,"pAliqAplic")),
            "issqn_retention":dominio("TP_RET_ISSQN",&t(dps,"tpRetISSQN"),"-"),"issqn_cleared":moeda(&iss)},
        "total_value":{"service_amount":moeda(&vserv),"discount_conditioned":"-","discount_unconditioned":"-","total_retentions":moeda(&t(val,"vTotalRet")),"net_value":moeda(&t(val,"vLiq")),"total_ibscbs":"-","net_value_ibscbs":"-"},
        "taker":pessoa(achar(dps,"toma"),true),"intermed":pessoa(achar(dps,"interm"),true),"dest":pessoa(filho(infd,"dest").or(achar(ibsd,"dest")),false),
    });
    let susp = achar(dps, "exigSusp");
    let tiposusp = dominio("TP_SUSP", &t(susp, "tpSusp"), "");
    if !tiposusp.is_empty() {
        dados["municipal_taxes"]["suspension_issqn"] = json!(reticencias(&tiposusp, 37));
    }
    let processo = t(susp, "nProcesso");
    if !processo.is_empty() {
        dados["municipal_taxes"]["suspension_number"] = json!(processo);
    }
    if achar(dps, "vDescCondIncond").is_some() {
        dados["municipal_taxes"]["discount_unconditioned"] = json!(moeda(&inc));
        dados["total_value"]["discount_unconditioned"] = json!(moeda(&inc));
        dados["total_value"]["discount_conditioned"] = json!(moeda(&cond));
    }
    let fed = achar(dps, "tribFed");
    let pis = t(fed, "vPis");
    let cofins = t(fed, "vCofins");
    let csll = t(fed, "vRetCSLL");
    // NT 008 v1.03: com PIS/COFINS retidos (tpRetPisCofins = 1), as contribuições retidas somam
    // CSLL, PIS e COFINS, e o débito de apuração própria fica zerado.
    let retido = t(fed, "tpRetPisCofins") == "1";
    let (retidas, pis_debito, cofins_debito) = if retido {
        (soma(&[&csll, &pis, &cofins]), moeda("0"), moeda("0"))
    } else {
        (moeda(&csll), moeda(&pis), moeda(&cofins))
    };
    dados["federal_taxes"] = json!({"irrf":moeda(&t(fed,"vRetIRRF")),"previdenciary_contribution":moeda(&t(fed,"vRetCP")),"social_contribution":retidas,
        "social_description":reticencias(&dominio("TP_RET_PIS_COFINS",&t(fed,"tpRetPisCofins"),"-"),35),"pis_debit":pis_debito,"cofins_debit":cofins_debito,
        "show_pis_cofins":um(&[&compet.chars().take(4).collect::<String>(),"0000"]) <= "2026"});
    let iv = filho(ibsn, "valores");
    let iuf = achar(iv, "uf");
    let imun = achar(iv, "mun");
    let ifed = achar(iv, "fed");
    let tot = achar(ibsn, "totCIBS");
    let loc = t(ibsn, "cLocalidadeIncid");
    let ibst = t(tot, "vIBSTot");
    let cbs = t(tot, "vCBS");
    dados["total_value"]["total_ibscbs"] = json!(soma(&[&ibst, &cbs]));
    // Sem o grupo IBSCBS na DPS, o "Valor Líquido + IBS/CBS" é o próprio vLiq (NT 008 v1.03).
    dados["total_value"]["net_value_ibscbs"] = json!(if ibsd.is_none() {
        moeda(&t(val, "vLiq"))
    } else {
        moeda(&t(tot, "vTotNF"))
    });
    let reds = [
        t(iuf, "pRedAliqUF"),
        t(imun, "pRedAliqMun"),
        t(ifed, "pRedAliqCBS"),
    ];
    let aliqs = [t(iuf, "pIBSUF"), t(imun, "pIBSMun")];
    // Ajustes da base do IBS/CBS (NT 008 v1.03). Padrão: desconto incondicionado + reembolsos +
    // ISSQN + PIS + COFINS + ajuste do comércio exterior. Especial: no lugar do ISSQN entram as
    // parcelas fora da base da locação de imóveis.
    let comext = t(achar(dps, "vAjusteBC"), "vAjusteBCIBSCBSComExt");
    let ajustes_ibscbs = if especial {
        soma_sem_sinal(&[&inc, &ree, &ajuste_imovel, &pis, &cofins, &comext])
    } else {
        soma_sem_sinal(&[&inc, &ree, &iss, &pis, &cofins, &comext])
    };
    dados["ibscbs"] = json!({"cst_cclasstrib":juntos(&[&t(ibsd,"CST"),&t(ibsd,"cClassTrib")]),"ind_op":juntos(&[&t(ibsd,"cIndOp"),&loc,&t(ibsn,"xLocalidadeIncid"),uf(&loc)]),
        "exclusions":ajustes_ibscbs,"bc_after":moeda(&t(iv,"vBC")),
        "red_aliq":if reds.iter().all(String::is_empty) {"-".into()} else {juntos(&[&percentual(&reds[0]),&percentual(&reds[1]),&percentual(&reds[2])])},
        "aliq_ibs":if aliqs.iter().all(String::is_empty) {"-".into()} else {juntos(&[&percentual(&aliqs[0]),&percentual(&aliqs[1])])},
        "aliq_efet_mun":percentual(&t(imun,"pAliqEfetMun")),"v_ibs_mun":moeda(&t(tot,"vIBSMun")),"aliq_efet_uf":percentual(&t(iuf,"pAliqEfetUF")),"v_ibs_uf":moeda(&t(tot,"vIBSUF")),
        "v_ibs_tot":moeda(&ibst),"aliq_cbs":percentual(&t(ifed,"pCBS")),"aliq_efet_cbs":percentual(&t(ifed,"pAliqEfetCBS")),"v_cbs":moeda(&cbs)});
    // Destinatário sem grupo próprio: indDest = 0 diz que é o próprio tomador/adquirente.
    let ind_dest = t(infd, "indDest");
    dados["dest_empty"] = json!(if dados["taker"].is_null() || ind_dest == "1" {
        "TXT_DEST_NOT_IDENTIFIED"
    } else {
        "TXT_DEST_IS_TAKER"
    });
    dados["especial"] = json!(especial);

    // Bloco "Simples Nacional": só para optantes (opSimpNac 2, 3 ou 4). A linha das alíquotas
    // e valores apurados sai quando o XML traz algum deles.
    let sn = achar(tot, "gTribSN");
    let sn_valores = [
        t(sn, "pIBSSN"),
        t(sn, "vIBSSN"),
        t(sn, "pCBSSN"),
        t(sn, "vCBSSN"),
    ];
    dados["simples_nacional"] = json!({
        "suppressed": !matches!(t(reg, "opSimpNac").as_str(), "2" | "3" | "4"),
        "receita": moeda(&t(iv, "vReceitaBrutaSN")),
        "p_ibs": percentual(&sn_valores[0]), "v_ibs": moeda(&sn_valores[1]),
        "p_cbs": percentual(&sn_valores[2]), "v_cbs": moeda(&sn_valores[3]),
        "linha2": sn_valores.iter().any(|v| !v.is_empty()),
    });

    // Blocos do DANFSe Especial: imóveis, bens móveis e condomínios.
    let imovel = filho(ibsd, "imovel");
    dados["imovel"] = if imovel.is_some() {
        let cmun_imovel = t(imovel, "cMun");
        let (nome_imovel, uf_imovel) = municipio(&cmun_imovel);
        let locacao = filho(imovel, "gLocacao");
        let (venc, _) = data(&t(locacao, "dVencOrig"));
        let linhas: Vec<Value> = filhos(imovel, "gUnidImob")
            .into_iter()
            .map(|u| {
                let cib = t(Some(u), "cCIB");
                let onde = if cib.is_empty() {
                    endereco_com_cep(filho(Some(u), "end"))
                } else {
                    cib
                };
                json!([ou(&reticencias(&onde, 77)), ou(&t(Some(u), "inscImobFisc"))])
            })
            .collect();
        json!({
            "city": juntos(&[&cmun_imovel, nome_imovel, um(&[uf_imovel, uf(&cmun_imovel)])]),
            "venc": ou(&venc),
            "locacao": locacao.is_some(),
            "copropriedade": percentual(&t(locacao, "pCopropriedade")),
            "v_tot_oper": moeda(&t(locacao, "vTotOper")),
            "v_desc_incond_tot": moeda(&t(locacao, "vDescIncondTot")),
            "v_desc_cond_tot": moeda(&t(locacao, "vDescCondTot")),
            "unidades": linhas,
        })
    } else {
        Value::Null
    };
    dados["bens"] = Value::Array(
        filhos(ibsd, "bensMoveis")
            .into_iter()
            .map(|b| {
                let ncm = crate::texto::only_digits(&t(Some(b), "cNCMBemMovel"));
                let ncm = if ncm.len() == 8 {
                    format!("{}.{}.{}", &ncm[..4], &ncm[4..6], &ncm[6..])
                } else {
                    ncm
                };
                json!([
                    ou(&ncm),
                    ou(&reticencias(&t(Some(b), "xNCMBemMovel"), 77)),
                    ou(&t(Some(b), "qtdNCMBemMovel"))
                ])
            })
            .collect(),
    );
    let condominios = filho(ibsd, "condominios");
    dados["condominio"] = if condominios.is_some() {
        let (venc, _) = data(&t(condominios, "dVencOrig"));
        let cobrancas: Vec<Value> = filhos(condominios, "gCobranca")
            .into_iter()
            .map(|c| {
                let tipo = t(Some(c), "tpCobranca");
                json!([
                    ou(&dominio("TP_COBRANCA", &tipo, &tipo)),
                    ou(&reticencias(&t(Some(c), "xTpCobranca"), 77)),
                    moeda(&t(Some(c), "vCobranca"))
                ])
            })
            .collect();
        let descontos: Vec<Value> = filhos(condominios, "gDesconto")
            .into_iter()
            .map(|d| {
                let tipo = t(Some(d), "tpDesconto");
                json!([
                    ou(&dominio("TP_DESCONTO", &tipo, &tipo)),
                    ou(&reticencias(&t(Some(d), "xTpDesconto"), 77)),
                    moeda(&t(Some(d), "vDesconto"))
                ])
            })
            .collect();
        json!({"venc": ou(&venc), "cobrancas": cobrancas, "descontos": descontos})
    } else {
        Value::Null
    };

    // Informações complementares, na ordem da NT 008 v1.03. Só o texto do contribuinte (xInfComp)
    // é abreviado para caber; os demais aparecem inteiros.
    let info = achar(serv, "infoCompl");
    let itens_pedido = info
        .map(|n| {
            n.descendants()
                .filter(|n| {
                    n.is_element()
                        && n.tag_name().name() == "xItemPed"
                        && n.tag_name().namespace() == Some(NS)
                })
                .filter_map(|n| n.text())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default();
    let mut itens: Vec<(&str, String)> = vec![
        ("NFS-e Subst.:", t(dps, "chSubstda")),
        ("Doc. Ref.:", t(info, "docRef")),
    ];
    if !especial {
        let obra = achar(serv, "obra");
        let obra_end = filho(obra, "end");
        itens.extend([
            ("Inf. Obra - Cód. Obra:", t(obra, "cObra")),
            ("Inf. Obra - CIB:", t(obra, "cCIB")),
            ("Inf. Obra - CEP:", t(obra_end, "CEP")),
            ("Inf. Obra - CEP Ext.:", t(obra_end, "cEndPost")),
            ("Insc. Imob.:", t(obra, "inscImobFisc")),
        ]);
        for u in unidades(achar(ibsd, "imovel")) {
            itens.extend([
                ("Inf. Imóvel - CIB:", t(Some(u), "cCIB")),
                ("Inf. Imóvel - CEP:", t(filho(Some(u), "end"), "CEP")),
                ("Insc. Imob.:", t(Some(u), "inscImobFisc")),
            ]);
        }
        itens.push(("Cod. Evt.:", t(serv, "idAtvEvt")));
    }
    itens.extend([
        ("Doc. Tec.:", t(info, "idDocTec")),
        ("Núm. Ped.:", t(info, "xPed")),
        ("Item Ped.:", itens_pedido),
    ]);
    if !especial {
        itens.push(("Inf. A. T. Mun.:", t(inf, "xOutInf")));
    }
    let segmentos: Vec<String> = itens
        .into_iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(rotulo, v)| format!("{rotulo} {v}"))
        .collect();
    let tributo = |valor: &str, pct: &str| {
        if !valor.is_empty() {
            moeda(valor)
        } else {
            percentual(pct)
        }
    };
    let sn_total = t(dps, "pTotTribSN");
    let aproximados = if sn_total.is_empty() {
        format!(
            "Totais Aproximados dos Tributos cfe. Lei nº 12.741/2012: Federais: {} ; Estaduais: {} ; Municipais: {}",
            tributo(&t(dps, "vTotTribFed"), &t(dps, "pTotTribFed")),
            tributo(&t(dps, "vTotTribEst"), &t(dps, "pTotTribEst")),
            tributo(&t(dps, "vTotTribMun"), &t(dps, "pTotTribMun"))
        )
    } else {
        format!(
            "Totais Aproximados dos Tributos cfe. Lei nº 12.741/2012: Alíquota no Simples Nacional: {}",
            percentual(&sn_total)
        )
    };
    dados["complementary_info"] = json!({"inf_cont": t(info, "xInfComp"), "segments": segmentos, "approx_taxes": aproximados});
    Ok(dados)
}
