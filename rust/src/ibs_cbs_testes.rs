//! Testes da estimativa do IBS e da CBS (`ibs_cbs.rs`), contra as notas reais de homologação.
use super::*;

fn dps(valores: &str, ibscbs: &str, competencia: &str, optante: &str) -> Vec<u8> {
    format!(
        "<DPS xmlns=\"http://www.sped.fazenda.gov.br/nfse\" versao=\"1.02\"><infDPS Id=\"DPS1\">\
         <tpAmb>2</tpAmb><dCompet>{competencia}</dCompet><cLocEmi>4316808</cLocEmi>\
         <prest><CNPJ>11222333000181</CNPJ><regTrib><opSimpNac>{optante}</opSimpNac></regTrib></prest>\
         <toma><end><endNac><cMun>4316808</cMun></endNac></end></toma>\
         <valores>{valores}</valores>{ibscbs}</infDPS></DPS>"
    )
    .into_bytes()
}

const LOCACAO: &str = "<vServPrest><vServ>3500.00</vServ></vServPrest><trib><tribMun><tribISSQN>4</tribISSQN>\
    <tpRetISSQN>1</tpRetISSQN></tribMun><tribFed><piscofins><CST>01</CST><vPis>22.75</vPis><vCofins>105.00</vCofins>\
    </piscofins><vRetIRRF>52.50</vRetIRRF><vRetCSLL>162.75</vRetCSLL></tribFed></trib>";
const LOCACAO_IBS: &str = "<IBSCBS><imovel><cMun>4316808</cMun><gLocacao><pCopropriedade>100.00</pCopropriedade></gLocacao>\
    <gUnidImob><gAjusteBCLocImoveis><tpAjusteBCLocImoveis>01</tpAjusteBCLocImoveis>\
    <vAjusteBCLocImoveis>150.00</vAjusteBCLocImoveis></gAjusteBCLocImoveis></gUnidImob></imovel>\
    <valores><trib><CST>200</CST><cClassTrib>200027</cClassTrib></trib></valores></IBSCBS>";
const SERVICO: &str = "<vServPrest><vServ>2120.00</vServ></vServPrest><trib><tribMun><tribISSQN>1</tribISSQN>\
    <tpRetISSQN>1</tpRetISSQN></tribMun><tribFed><piscofins><CST>01</CST><vPis>13.78</vPis><vCofins>63.60</vCofins>\
    </piscofins><vRetIRRF>31.80</vRetIRRF><vRetCSLL>98.58</vRetCSLL></tribFed></trib>";
const SERVICO_IBS: &str =
    "<IBSCBS><valores><trib><CST>000</CST><cClassTrib>000001</cClassTrib></trib></valores></IBSCBS>";

/// A calculadora de testes como respondeu em 18/12/2026.
fn piloto(url: &str) -> Res<RespostaHttp> {
    let corpo = if url.contains("aliquota-uniao") {
        r#"{"aliquotaPropria":11.2,"aliquotaReferencia":11.3,"formaAplicacao":"SUBSTITUICAO"}"#
    } else {
        r#"{"aliquotaReferencia":0.05}"#
    };
    Ok((200, vec![], corpo.as_bytes().to_vec()))
}

fn sem_a_data(_: &str) -> Res<RespostaHttp> {
    Ok((404, vec![], b"{}".to_vec()))
}

/// As respostas guardadas são do processo inteiro: um teste de cada vez, começando do zero.
fn trava() -> std::sync::MutexGuard<'static, ()> {
    static T: Mutex<()> = Mutex::new(());
    let g = T.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    esquecer();
    g
}

fn valores(r: &Value) -> Vec<&str> {
    r["linhas"].as_array().unwrap().iter().map(|l| l["valor_num"].as_str().unwrap()).collect()
}

#[test]
fn reproduz_a_nota_108_de_homologacao() {
    let _t = trava();
    // Aluguel comercial de R$ 3.500 com R$ 150 de IPTU fora da base. A SEFIN devolveu vBC
    // 3222,25, CBS 108,27, IBS 0,48 + 0,48 e vTotNF 3284,75.
    let c = consulta_da_dps(&dps(LOCACAO, LOCACAO_IBS, "2026-12-18", "1"), "2");
    let r = estimar(&c, None, Some(&piloto)).unwrap();
    assert_eq!(r["base"], "3222.25");
    assert_eq!(valores(&r), ["108.27", "0.48", "0.48"]);
    assert_eq!(r["nota"], "3284.75");
    assert_eq!(r["linhas"][0]["reducao"], "70%");
    assert_eq!(r["linhas"][0]["efetiva"], "3,36%");
    assert_eq!(r["linhas"][1]["efetiva"], "0,015%");
}

#[test]
fn reproduz_a_nota_107_de_homologacao() {
    let _t = trava();
    let c = consulta_da_dps(&dps(SERVICO, SERVICO_IBS, "2026-12-18", "1"), "2");
    let r = estimar(&c, Some("53.00"), Some(&piloto)).unwrap();
    assert_eq!(r["base"], "1989.62");
    assert_eq!(valores(&r), ["222.84", "0.99", "0.99"]);
    // Sem a alíquota do município a base não desconta o ISSQN, e a tela diz isso.
    let sem = estimar(&c, None, Some(&piloto)).unwrap();
    assert_eq!(sem["base"], "2042.62");
    assert_eq!(sem["iss_descontado"], false);
    assert!(sem["notas"][0].as_str().unwrap().contains("ISSQN"));
}

#[test]
fn de_marco_de_2027_em_diante_o_imposto_soma_ao_total_e_a_base_nao_desconta_pis_cofins() {
    let _t = trava();
    let c = consulta_da_dps(&dps(LOCACAO, LOCACAO_IBS, "2027-03-01", "1"), "1");
    let r = estimar(&c, None, Some(&sem_a_data)).unwrap();
    assert_eq!(r["base"], "3350.00");
    // 10,4% com redução de 70% = 3,12%. A calculadora oficial (piloto) deu os mesmos valores para
    // esta base e estas alíquotas em 19/12/2026.
    assert_eq!(r["linhas"][0]["aliquota"], "10,40%");
    assert_eq!(r["linhas"][0]["efetiva"], "3,12%");
    assert_eq!(valores(&r), ["104.52", "0.50", "0.50"]);
    assert_eq!(r["por_fora"], true);
    assert_eq!(r["nota"], "3390.27"); // 3500 − 52,50 − 162,75 + 105,52
    assert!(r["fonte"].as_str().unwrap().contains("Senado"));
}

/// O mesmo caso pedido à calculadora oficial (piloto) em 19/12/2026, com as alíquotas da lei.
#[test]
fn servico_de_mil_reais_em_2027_como_na_calculadora_oficial() {
    let _t = trava();
    let c = json!({"estimar":true, "ambiente":"1", "competencia":"2027-03-05", "municipio":"4316808",
                   "classe":"000001", "v_serv":"1000.00", "iss":false, "liquido":"1000.00"});
    let r = estimar(&c, None, Some(&sem_a_data)).unwrap();
    assert_eq!(valores(&r), ["104.00", "0.50", "0.50"]);
    assert_eq!(r["nota"], "1105.00");
}

#[test]
fn em_2026_valem_as_aliquotas_de_teste_e_o_total_nao_muda() {
    let _t = trava();
    let c = consulta_da_dps(&dps(SERVICO, SERVICO_IBS, "2026-12-31", "1"), "1");
    let r = estimar(&c, Some("53.00"), Some(&sem_a_data)).unwrap();
    assert_eq!(valores(&r), ["17.91", "1.99", "0.00"]);
    assert_eq!(r["por_fora"], false);
    assert_eq!(r["nota"], "1989.62"); // 2120 − 31,80 − 98,58
}

/// Janeiro e fevereiro de 2027 (comunicado conjunto RFB/CGIBS de 23/12/2026): o destaque já leva
/// 10,4% e 0,1%, mas é teste. PIS e COFINS continuam, saem da base, e o valor a receber não muda.
/// Vale igual sem a calculadora e com ela respondendo só a alíquota de referência.
#[test]
fn em_janeiro_e_fevereiro_de_2027_a_aliquota_e_a_real_e_nada_e_cobrado() {
    let _t = trava();
    let cheia = |url: &str| -> Res<RespostaHttp> {
        let corpo: &[u8] = if url.contains("aliquota-uniao") {
            br#"{"aliquotaReferencia":10.5}"#
        } else {
            br#"{"aliquotaReferencia":0.05}"#
        };
        Ok((200, vec![], corpo.to_vec()))
    };
    for competencia in ["2027-01-01", "2027-02-28"] {
        let c = consulta_da_dps(&dps(SERVICO, SERVICO_IBS, competencia, "1"), "1");
        for http in [&sem_a_data as Http, &cheia as Http] {
            esquecer();
            let r = estimar(&c, Some("53.00"), Some(http)).unwrap();
            assert_eq!(r["base"], "1989.62", "{competencia}: PIS e COFINS ainda saem da base");
            assert_eq!(r["linhas"][0]["aliquota"], "10,40%", "{competencia}");
            assert_eq!(valores(&r), ["206.92", "0.99", "0.99"], "{competencia}");
            assert_eq!(r["por_fora"], false);
            assert_eq!(r["nota"], "1989.62");
            assert!(r["notas"].to_string().contains("28/02/2027"));
        }
    }
    // Aluguel (200027): os 70% de redução valem também em janeiro.
    esquecer();
    let c = consulta_da_dps(&dps(LOCACAO, LOCACAO_IBS, "2027-01-05", "1"), "1");
    let r = estimar(&c, None, Some(&sem_a_data)).unwrap();
    assert_eq!(r["linhas"][0]["efetiva"], "3,12%");
    assert!(r["fonte"].as_str().unwrap().contains("23/12/2026"));
    // O último dia de 2026 segue com as alíquotas de 2026.
    assert_eq!(da_lei("1", "2026-12-31").unwrap().0.cbs, pct(90));
    assert_eq!(da_lei("1", "2027-01-01").unwrap().0.cbs, pct(1040));
}

#[test]
fn issqn_retido_sai_do_liquido_e_da_base() {
    let _t = trava();
    let retido = SERVICO.replace("<tpRetISSQN>1<", "<tpRetISSQN>2<");
    let c = consulta_da_dps(&dps(&retido, SERVICO_IBS, "2027-03-10", "1"), "1");
    let r = estimar(&c, Some("53.00"), Some(&sem_a_data)).unwrap();
    assert_eq!(r["base"], "2067.00");
    assert_eq!(valores(&r), ["214.97", "1.03", "1.03"]);
    assert_eq!(r["nota"], "2153.65"); // 2120 − 130,38 − 53 + 217,03
}

#[test]
fn de_2028_em_diante_so_com_a_calculadora() {
    let _t = trava();
    let c = consulta_da_dps(&dps(SERVICO, SERVICO_IBS, "2028-01-10", "1"), "1");
    let r = estimar(&c, Some("0"), Some(&sem_a_data)).unwrap();
    assert_eq!(r["estimada"], false);
    assert!(r["motivo"].as_str().unwrap().contains("2028"));
}

#[test]
fn referencia_sem_aliquota_propria_perde_um_decimo_em_2027_e_2028() {
    let _t = trava();
    let so_referencia = |url: &str| -> Res<RespostaHttp> {
        let corpo: &[u8] = if url.contains("aliquota-uniao") {
            br#"{"aliquotaReferencia":10.5}"#
        } else {
            br#"{"aliquotaReferencia":0.05}"#
        };
        Ok((200, vec![], corpo.to_vec()))
    };
    assert_eq!(da_calculadora("1", "4316808", "2027-03-01", Some(&so_referencia)).unwrap().cbs, pct(1040));
    assert_eq!(da_calculadora("1", "4316808", "2029-02-01", Some(&so_referencia)).unwrap().cbs, pct(1050));
    // A alíquota de 2026 (0,9) nunca é mexida.
    let de_2026 =
        |_: &str| -> Res<RespostaHttp> { Ok((200, vec![], br#"{"aliquotaReferencia":0.9}"#.to_vec())) };
    assert_eq!(da_calculadora("1", "4316808", "2026-12-18", Some(&de_2026)).unwrap().cbs, pct(90));
}

#[test]
fn a_resposta_fica_guardada_e_a_falha_tambem() {
    let _t = trava();
    let vezes = std::cell::Cell::new(0);
    let conta = |u: &str| {
        vezes.set(vezes.get() + 1);
        piloto(u)
    };
    for _ in 0..3 {
        assert!(da_calculadora("2", "4316808", "2026-12-18", Some(&conta)).is_some());
    }
    assert_eq!(vezes.get(), 3); // uma pergunta de cada: União, estado e município
    let sem_rede = |_: &str| -> Res<RespostaHttp> {
        vezes.set(vezes.get() + 1);
        Err(Erro::novo("ConnectionError", "recusada"))
    };
    for _ in 0..3 {
        assert!(da_calculadora("1", "4316808", "2026-12-18", Some(&sem_rede)).is_none());
    }
    assert_eq!(vezes.get(), 4);
}

#[test]
fn quando_nao_da_para_estimar_diz_o_motivo() {
    let simples = consulta_da_dps(&dps(SERVICO, SERVICO_IBS, "2027-01-05", "3"), "1");
    assert_eq!(simples["estimar"], false);
    assert!(simples["motivo"].as_str().unwrap().contains("DAS"));
    assert!(estimar(&simples, None, None).is_err());
    let sem_grupo = consulta_da_dps(&dps(SERVICO, "", "2026-12-18", "1"), "1");
    assert_eq!(sem_grupo["sem_grupo"], true);
    let motivo = |cst: &str, classe: &str| {
        let g = SERVICO_IBS.replace("000001", classe).replace(">000<", &format!(">{cst}<"));
        consulta_da_dps(&dps(SERVICO, &g, "2026-12-18", "1"), "1")["motivo"].as_str().unwrap().to_string()
    };
    assert!(motivo("410", "410999").contains("não tem"));
    assert!(motivo("221", "221001").contains("própria"));
    assert!(motivo("515", "515001").contains("diferimento"));
    assert!(motivo("999", "999999").contains("fora da tabela"));
    assert_eq!(consulta_da_dps(b"nada", "1")["estimar"], false);
}

#[test]
fn copropriedade_conta_so_a_parte_do_locador() {
    let metade = LOCACAO_IBS.replace(">100.00<", ">50.00<");
    let c = consulta_da_dps(&dps(LOCACAO, &metade, "2027-01-01", "1"), "1");
    assert_eq!(c["ajustes"], "75.00");
}

#[test]
fn a_explicacao_diz_a_reducao() {
    assert!(explicacao("200027").starts_with("Redução de 70% nas alíquotas do IBS e da CBS."));
    assert!(explicacao("000001").starts_with("Alíquota cheia"));
    assert!(explicacao("200025").starts_with("Redução de 100% na CBS e de 60% no IBS."));
    assert!(explicacao("410999").starts_with("Sem IBS e CBS"));
    assert!(explicacao("221001").starts_with("Alíquota fixa"));
    assert_eq!(explicacao("999999"), "");
    assert_eq!(explicacao(""), "");
}

#[test]
fn toda_classificacao_da_nfse_tem_a_reducao() {
    let v: Value = serde_json::from_str(
        include_str!("../../configs/rtc_classificacoes.json").trim_start_matches('\u{feff}'),
    )
    .unwrap();
    let lista = v["classificacoes"].as_array().unwrap();
    assert!(lista.len() > 50);
    for c in lista {
        let codigo = c["codigo"].as_str().unwrap();
        let achada = classe(codigo).unwrap_or_else(|| panic!("{codigo} sem redução na tabela"));
        // CST 200 = alíquota reduzida: tem de haver redução.
        if c["cst"] == "200" {
            assert!(achada.reducao_cbs > 0, "{codigo}");
        }
    }
}
