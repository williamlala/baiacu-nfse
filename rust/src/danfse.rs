//! DANFSe local, portada da BrazilFiscalReport usada no Python (LGPL-3.0), no leiaute da
//! NT 008 v1.03: o modelo Padrão (v2.1) e o Especial (v1.0) das operações 99.02 a 99.05.
//! Ver recursos/danfse/ORIGEM.md para a origem dos textos e das medidas.
use std::sync::OnceLock;

use serde_json::Value;

use crate::danfse_dados::{self, dominios};
use crate::erro::Res;
use crate::pdf::{self, ALTURA, LARGURA, Pagina};

const LINHA: f64 = 6.4;
const FAIXA: f64 = 3.4;
const BX: f64 = 3.0;
const BW: f64 = LARGURA - 6.0;
const COL: f64 = BW / 4.0;

fn campos() -> &'static Value {
    static C: OnceLock<Value> = OnceLock::new();
    C.get_or_init(|| {
        serde_json::from_str(include_str!("../recursos/danfse/campos.json")).unwrap_or(Value::Null)
    })
}

/// Inicializa somente recursos fixos antes da primeira DANFSe.
pub fn aquecer() {
    campos();
    danfse_dados::aquecer();
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

/// Registros mostrados por campo antes do "(...)" (NT 008 v1.03, Anexo II, notas 5 e 6).
const ATE_5: usize = 5;
const ATE_10: usize = 10;
/// Linha de cada registro dos blocos do DANFSe Especial.
const REGISTRO: f64 = 2.6;

struct Desenho {
    pagina: Pagina,
    dados: Value,
    y: f64,
    /// Registros por campo nos blocos de imóveis, condomínios e bens móveis. Só diminuem quando
    /// a página não comporta todos (o "(...)" mostra que há mais).
    ate_5: usize,
    ate_10: usize,
}

/// Altura de um campo com um registro por linha, contando o "(...)".
fn altura_lista(registros: usize, limite: usize) -> f64 {
    let linhas = registros.clamp(1, limite) + usize::from(registros > limite);
    LINHA.max(3.8 + linhas as f64 * REGISTRO)
}

fn verdade(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

fn quantos(v: &Value) -> usize {
    v.as_array().map(Vec::len).unwrap_or(0)
}

impl Desenho {
    fn sombra(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.pagina
            .retangulo(x, y + 0.15, w, h - 0.15, Some(242), 0.0);
    }

    fn horizontal(&mut self) {
        self.pagina.linha(BX, self.y, BX + BW, self.y, 0.176);
    }

    fn titulo(&mut self, t: &str) {
        self.sombra(BX, self.y, COL, LINHA);
        self.pagina.celula(
            BX + 0.8,
            self.y,
            COL - 1.6,
            LINHA,
            t,
            7.0,
            true,
            false,
            false,
        );
    }

    fn campo(
        &mut self,
        col: usize,
        span: usize,
        rotulo: &str,
        valor: &str,
        sombra: bool,
        id: bool,
    ) {
        let x = BX + col as f64 * COL;
        let w = span as f64 * COL;
        if sombra {
            self.sombra(x, self.y, w, if id { 6.9 } else { LINHA });
        }
        let (tam, dy, hr, dyv, hv) = if id {
            (7.0, 0.6, 2.4, 3.6, 2.8)
        } else {
            (6.0, 0.5, 2.2, 3.0, 2.6)
        };
        let rotulo = pdf::cortar(rotulo, w - 1.6, tam, true);
        let valor = pdf::cortar(
            if valor.is_empty() { "-" } else { valor },
            w - 1.6,
            7.0,
            false,
        );
        self.pagina.celula(
            x + 0.8,
            self.y + dy,
            w - 1.6,
            hr,
            &rotulo,
            tam,
            true,
            false,
            false,
        );
        self.pagina.celula(
            x + 0.8,
            self.y + dyv,
            w - 1.6,
            hv,
            &valor,
            7.0,
            false,
            false,
            false,
        );
    }

    fn faixa(&mut self, t: &str) {
        self.pagina
            .celula(BX, self.y, BW, FAIXA, t, 7.0, true, true, false);
        self.y += FAIXA;
        self.horizontal();
    }

    fn especial(&self) -> bool {
        verdade(&self.dados["especial"])
    }

    fn grupo(&mut self, nome: &str) {
        self.grupo_de(nome, nome);
    }

    /// Desenha o modelo `modelo` de campos.json com os dados de `nome`.
    fn grupo_de(&mut self, modelo: &str, nome: &str) {
        let campos = campos();
        let v = self.dados[nome].clone();
        let mut ativo = true;
        if let Some(comandos) = campos[modelo].as_array() {
            for c in comandos {
                match c[0].as_str().unwrap_or("") {
                    "se" => ativo = v[c[1].as_str().unwrap_or("")].as_bool().unwrap_or(false),
                    "fim_se" => ativo = true,
                    "titulo" if ativo => self.titulo(c[1].as_str().unwrap_or("")),
                    "linha" if ativo => self.y += LINHA,
                    "campo" if ativo => self.campo(
                        c[1].as_u64().unwrap_or(0) as usize,
                        c[2].as_u64().unwrap_or(1) as usize,
                        c[3].as_str().unwrap_or(""),
                        s(&v, c[4].as_str().unwrap_or("")),
                        c[5].as_bool().unwrap_or(false),
                        false,
                    ),
                    _ => {}
                }
            }
        }
        self.horizontal();
    }

    fn pessoa(&mut self, nome: &str, titulo: &str, inscricao: bool, vazio: &str) {
        let p = self.dados[nome].clone();
        if p.is_null() {
            self.faixa(dominios()[vazio].as_str().unwrap_or(""));
            return;
        }
        self.titulo(titulo);
        self.campo(1, 1, "CNPJ / CPF / NIF", s(&p, "id"), false, false);
        if inscricao {
            self.campo(
                2,
                1,
                "Indicador Municipal (Inscrição)",
                s(&p, "municipal_registration"),
                false,
                false,
            );
        }
        self.campo(3, 1, "Telefone", s(&p, "phone"), false, false);
        self.y += LINHA;
        self.campo(0, 2, "Nome / Nome Empresarial", s(&p, "name"), false, false);
        self.campo(2, 1, "Município / Sigla UF", s(&p, "city"), false, false);
        self.campo(3, 1, "Código IBGE / CEP", s(&p, "ibge_cep"), false, false);
        self.y += LINHA;
        self.campo(0, 2, "Endereço", s(&p, "address"), false, false);
        self.campo(2, 2, "E-mail", s(&p, "email"), false, false);
        self.y += LINHA;
        self.horizontal();
    }

    fn cabecalho(&mut self) {
        self.y = 3.0;
        self.sombra(BX, self.y, BW, 11.6);
        self.pagina.logo(BX + 2.0, self.y + 1.8, 8.0);
        let especial = self.especial();
        self.pagina.varias(
            BX + COL,
            self.y + 1.6,
            COL * 2.0,
            3.6,
            if especial {
                "DANFSe Especial – v1.0\nDocumento Auxiliar da NFS-e"
            } else {
                "DANFSe v2.1\nDocumento Auxiliar da NFS-e"
            },
            9.0,
            true,
            true,
        );
        if s(&self.dados, "environment") == "2" {
            self.pagina.celula(
                BX + COL,
                self.y + 8.8,
                COL * 2.0,
                2.6,
                dominios()["TXT_NO_LEGAL_VALIDITY"].as_str().unwrap_or(""),
                9.0,
                true,
                true,
                true,
            );
        }
        let cab = &self.dados["header"];
        let x = BX + 3.0 * COL + 0.8;
        let w = COL - 1.6;
        if especial {
            // Especial: sem município e sem ambiente gerador (NT 008 v1.03, item 3.4).
            self.pagina.celula(
                x,
                self.y + 1.2,
                w,
                3.0,
                dominios()["TXT_NO_ISSQN_HEADER"].as_str().unwrap_or(""),
                8.0,
                false,
                false,
                false,
            );
        } else if !s(cab, "city").is_empty() {
            self.pagina.celula(
                x,
                self.y + 1.2,
                w,
                3.0,
                &pdf::cortar(&format!("Município: {}", s(cab, "city")), w, 8.0, false),
                8.0,
                false,
                false,
                false,
            );
        }
        if !especial {
            self.pagina.celula(
                x,
                self.y + 6.4,
                w,
                2.2,
                &format!("Ambiente Gerador: {}", s(cab, "amb_ger")),
                6.0,
                false,
                false,
                false,
            );
        }
        self.pagina.celula(
            x,
            self.y + 9.0,
            w,
            2.2,
            &format!("Tipo de Ambiente: {}", s(cab, "tp_amb")),
            6.0,
            false,
            false,
            false,
        );
        self.y += 11.6;
        self.horizontal();
    }

    fn identificacao(&mut self) -> Res<()> {
        let d = self.dados.clone();
        let y0 = self.y;
        self.pagina.celula(
            BX + 0.8,
            y0 + 0.8,
            COL * 3.0,
            2.4,
            "CHAVE DE ACESSO DA NFS-e",
            7.0,
            true,
            false,
            false,
        );
        self.pagina.celula(
            BX + 0.8,
            y0 + 3.8,
            COL * 3.0,
            2.8,
            s(&d, "key_nfse"),
            7.0,
            false,
            false,
            false,
        );
        self.y = y0 + 7.9;
        self.campo(0, 1, "NÚMERO DA NFS-e", s(&d, "nfse_number"), false, true);
        self.campo(
            1,
            1,
            "COMPETÊNCIA DA NFS-e",
            s(&d, "compet_fmt"),
            false,
            true,
        );
        self.campo(
            2,
            1,
            "DATA E HORA DA EMISSÃO DA NFS-e",
            format!("{} {}", s(&d, "dt_nfse"), s(&d, "hr_nfse")).trim(),
            false,
            true,
        );
        self.y += 6.9;
        self.campo(0, 1, "NÚMERO DA DPS", s(&d, "dps_number"), false, true);
        self.campo(1, 1, "SÉRIE DA DPS", s(&d, "dps_serie"), false, true);
        self.campo(
            2,
            1,
            "DATA E HORA DA EMISSÃO DA DPS",
            format!("{} {}", s(&d, "dt_dps"), s(&d, "hr_dps")).trim(),
            false,
            true,
        );
        self.y += 6.9;
        self.campo(0, 1, "EMITENTE DA NFS-e", s(&d, "emitter_type"), true, true);
        self.campo(1, 1, "SITUAÇÃO DA NFS-e", s(&d, "status"), false, true);
        self.campo(2, 1, "FINALIDADE", s(&d, "purpose"), false, true);
        let url = format!(
            "https://www.nfse.gov.br/ConsultaPublica/?tpc=1&chave={}",
            s(&d, "key_nfse")
        );
        let (largura, matriz) = crate::qr_danfse::gerar(&url)?;
        self.pagina.qr(&matriz, largura)?;
        self.pagina.varias(
            158.0,
            34.3,
            49.0,
            2.1,
            dominios()["TXT_QR_CODE"].as_str().unwrap_or(""),
            6.0,
            false,
            false,
        );
        self.y += 6.9;
        self.horizontal();
        Ok(())
    }

    /// Texto sem rótulo numa faixa de colunas (descrições dos códigos).
    fn texto_solto(&mut self, col: usize, span: usize, texto: &str) {
        let x = BX + col as f64 * COL;
        let w = span as f64 * COL;
        self.pagina.celula(
            x + 0.8,
            self.y + 0.5,
            w - 1.6,
            2.8,
            &pdf::cortar(if texto.is_empty() { "-" } else { texto }, w - 1.6, 7.0, false),
            7.0,
            false,
            false,
            false,
        );
    }

    /// Altura dos blocos que vêm depois da descrição do serviço/operação.
    fn altura_apos_descricao(&self) -> f64 {
        let d = &self.dados;
        let fed = LINHA
            + if verdade(&d["federal_taxes"]["show_pis_cofins"]) {
                LINHA
            } else {
                0.0
            };
        let sn = &d["simples_nacional"];
        let simples = if verdade(&sn["suppressed"]) {
            0.0
        } else if verdade(&sn["linha2"]) {
            2.0 * LINHA
        } else {
            LINHA
        };
        let complementos = FAIXA + 0.5 + 6.0 + 1.0;
        // IBS/CBS (4 linhas) e valor total (2 linhas).
        let comum = fed + 6.0 * LINHA + simples + complementos;
        if self.especial() {
            comum + self.altura_blocos_especiais()
        } else if verdade(&d["municipal_taxes"]["suppressed"]) {
            comum + FAIXA
        } else {
            comum + 4.0 * LINHA
        }
    }

    fn altura_blocos_especiais(&self) -> f64 {
        let d = &self.dados;
        let mut h = 0.0;
        let im = &d["imovel"];
        if !im.is_null() {
            h += LINHA
                + if verdade(&im["locacao"]) { LINHA } else { 0.0 }
                + altura_lista(quantos(&im["unidades"]), self.ate_5);
        }
        let bens = quantos(&d["bens"]);
        if bens > 0 {
            h += LINHA + altura_lista(bens, self.ate_10);
        }
        let cond = &d["condominio"];
        if !cond.is_null() {
            h += LINHA + altura_lista(quantos(&cond["cobrancas"]), self.ate_5);
            let descontos = quantos(&cond["descontos"]);
            if descontos > 0 {
                h += altura_lista(descontos, self.ate_5);
            }
        }
        h
    }

    fn servico(&mut self) {
        let v = self.dados["service"].clone();
        let especial = self.especial();
        if especial {
            self.titulo("OPERAÇÃO / FORNECIMENTO");
            self.campo(
                1,
                1,
                "Código de Tributação Nacional",
                s(&v, "nac_code"),
                false,
                false,
            );
        } else {
            self.titulo("SERVIÇO PRESTADO");
            self.campo(
                1,
                1,
                "Código de Tributação Nacional / Municipal",
                s(&v, "tax_code"),
                false,
                false,
            );
        }
        self.campo(2, 1, "Código da NBS", s(&v, "nbs"), false, false);
        self.campo(
            3,
            1,
            if especial {
                "Local da Operação / Sigla UF / País"
            } else {
                "Local da Prestação / Sigla UF / País"
            },
            s(&v, "place_of_provision"),
            false,
            false,
        );
        self.y += LINHA;
        if especial {
            self.texto_solto(0, 2, s(&v, "nac_desc"));
            self.texto_solto(2, 2, s(&v, "nbs_desc"));
        } else {
            self.texto_solto(0, 4, s(&v, "tax_code_description"));
        }
        self.y += 3.8;
        // Código da Atividade do Simples Nacional: a linha sai só quando a nota o traz.
        if !s(&v, "atv_sn").is_empty() {
            self.campo(
                0,
                4,
                "Código da Atividade do Simples Nacional",
                s(&v, "atv_sn"),
                false,
                false,
            );
            self.y += LINHA;
        }
        self.pagina.celula(
            BX + 0.8,
            self.y + 0.5,
            BW - 1.6,
            2.2,
            if especial {
                "Descrição da Operação"
            } else {
                "Descrição do Serviço"
            },
            6.0,
            true,
            false,
            false,
        );
        // Muitos imóveis, cobranças ou bens: mostra menos registros (com "(...)") para a
        // descrição ter ao menos uma linha.
        let disponivel = |d: &Self| ALTURA - 2.0 - d.altura_apos_descricao() - (d.y + 3.0);
        while disponivel(self) < REGISTRO && (self.ate_5 > 1 || self.ate_10 > 1) {
            self.ate_5 = self.ate_5.saturating_sub(1).max(1);
            self.ate_10 = self.ate_10.saturating_sub(2).max(1);
        }
        let maximo = (disponivel(self) / REGISTRO).floor().max(1.0) as usize;
        let mut ls = pdf::linhas(s(&v, "description"), BW - 1.6, 7.0, false);
        if ls.len() > maximo {
            ls.truncate(maximo);
            if let Some(ultima) = ls.last_mut() {
                *ultima = format!(
                    "{}...",
                    ultima
                        .chars()
                        .take(ultima.chars().count().saturating_sub(4))
                        .collect::<String>()
                );
            }
        }
        let fim = self.pagina.varias(
            BX + 0.8,
            self.y + 3.0,
            BW - 1.6,
            REGISTRO,
            &ls.join("\n"),
            7.0,
            false,
            false,
        );
        self.y = fim.max(self.y + 5.6) + 0.6;
        self.horizontal();
    }

    /// Campos com rótulo e um registro por linha, até `limite`; depois, "(...)".
    fn lista(&mut self, colunas: &[(usize, usize, &str)], registros: &[Value], limite: usize) {
        let y0 = self.y;
        for (i, (col, span, rotulo)) in colunas.iter().enumerate() {
            let x = BX + *col as f64 * COL + 0.8;
            let w = *span as f64 * COL - 1.6;
            self.pagina.celula(
                x,
                y0 + 0.5,
                w,
                2.2,
                &pdf::cortar(rotulo, w, 6.0, true),
                6.0,
                true,
                false,
                false,
            );
            let mut linhas: Vec<String> = registros
                .iter()
                .take(limite)
                .map(|r| r[i].as_str().unwrap_or("-").to_string())
                .collect();
            if linhas.is_empty() {
                linhas.push("-".into());
            }
            if registros.len() > limite {
                linhas.push("(...)".into());
            }
            for (j, linha) in linhas.iter().enumerate() {
                self.pagina.celula(
                    x,
                    y0 + 3.0 + j as f64 * REGISTRO,
                    w,
                    REGISTRO,
                    &pdf::cortar(linha, w, 7.0, false),
                    7.0,
                    false,
                    false,
                    false,
                );
            }
        }
        self.y = y0 + altura_lista(registros.len(), limite);
    }

    fn imoveis(&mut self) {
        let im = self.dados["imovel"].clone();
        if im.is_null() {
            return;
        }
        self.titulo("IMÓVEIS OBJETO DA OPERAÇÃO");
        self.campo(
            1,
            2,
            "Código IBGE / Município / Sigla UF",
            s(&im, "city"),
            false,
            false,
        );
        self.campo(
            3,
            1,
            "Data de Vencimento Original",
            s(&im, "venc"),
            false,
            false,
        );
        self.y += LINHA;
        // Copropriedade e valores da operação: só na locação (o condomínio não tem gLocacao).
        if verdade(&im["locacao"]) {
            self.campo(
                0,
                1,
                "Percentual de Copropriedade",
                s(&im, "copropriedade"),
                false,
                false,
            );
            self.campo(
                1,
                1,
                "Valor Total da Operação com Bem Imóvel",
                s(&im, "v_tot_oper"),
                false,
                false,
            );
            self.campo(
                2,
                1,
                "Valor Total do Desconto Incondicionado",
                s(&im, "v_desc_incond_tot"),
                false,
                false,
            );
            self.campo(
                3,
                1,
                "Valor Total do Desconto Condicionado",
                s(&im, "v_desc_cond_tot"),
                false,
                false,
            );
            self.y += LINHA;
        }
        let unidades = im["unidades"].as_array().cloned().unwrap_or_default();
        self.lista(
            &[
                (0, 3, "CIB(s) / Endereço(s)"),
                (3, 1, "Inscrição(ões) Imobiliária(s)"),
            ],
            &unidades,
            self.ate_5,
        );
        self.horizontal();
    }

    fn bens(&mut self) {
        let bens = self.dados["bens"].as_array().cloned().unwrap_or_default();
        if bens.is_empty() {
            return;
        }
        self.titulo("BENS MÓVEIS OBJETO DA OPERAÇÃO");
        self.y += LINHA;
        self.lista(
            &[
                (0, 1, "Código NCM do(s) Bem(ns) Móvel(is)"),
                (1, 2, "Descrição do(s) Bem(ns) Móvel(is)"),
                (3, 1, "Quantidade do(s) Bem(ns) Móvel(is)"),
            ],
            &bens,
            self.ate_10,
        );
        self.horizontal();
    }

    fn condominios(&mut self) {
        let cond = self.dados["condominio"].clone();
        if cond.is_null() {
            return;
        }
        self.titulo("OPERAÇÕES DE CONDOMÍNIOS");
        self.campo(
            3,
            1,
            "Data de Vencimento Original",
            s(&cond, "venc"),
            false,
            false,
        );
        self.y += LINHA;
        let cobrancas = cond["cobrancas"].as_array().cloned().unwrap_or_default();
        self.lista(
            &[
                (0, 1, "Tipo(s) de Cobrança"),
                (1, 2, "Descrição do(s) Tipo(s) de Cobrança"),
                (3, 1, "Valor da(s) Cobrança(s)"),
            ],
            &cobrancas,
            self.ate_5,
        );
        let descontos = cond["descontos"].as_array().cloned().unwrap_or_default();
        if !descontos.is_empty() {
            self.lista(
                &[
                    (0, 1, "Tipo(s) de Desconto"),
                    (1, 2, "Descrição do(s) Tipo(s) de Desconto"),
                    (3, 1, "Valor do(s) Desconto(s)"),
                ],
                &descontos,
                self.ate_5,
            );
        }
        self.horizontal();
    }

    fn complementos(&mut self) {
        self.pagina.celula(
            BX + 0.8,
            self.y,
            BW - 1.6,
            FAIXA + 0.5,
            "INFORMAÇÕES COMPLEMENTARES",
            7.0,
            true,
            false,
            false,
        );
        self.y += FAIXA + 0.5;
        let info = &self.dados["complementary_info"];
        let demais: Vec<&str> = info["segments"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let contribuinte = s(info, "inf_cont");
        let aprox = s(info, "approx_taxes");
        let maximo = ((ALTURA - 2.0 - self.y - 1.0) / REGISTRO).floor().max(1.0) as usize;
        let montar = |limite: usize| {
            let mut partes = Vec::new();
            if !contribuinte.is_empty() && limite > 0 {
                partes.push(format!(
                    "Inf. Cont.: {}",
                    if contribuinte.chars().count() > limite {
                        format!("{}...", contribuinte.chars().take(limite).collect::<String>())
                    } else {
                        contribuinte.to_string()
                    }
                ));
            }
            partes.extend(demais.iter().map(|x| x.to_string()));
            partes.push(aprox.to_string());
            partes.join(" | ")
        };
        let cabe = |texto: &str| pdf::linhas(texto, BW - 1.6, 7.0, false).len() <= maximo;
        let mut limite = 1997;
        let mut texto = montar(limite);
        while !cabe(&texto) && limite > 0 {
            limite = limite.saturating_sub(100);
            texto = montar(limite);
        }
        if !cabe(&texto) {
            // Nem sem o texto do contribuinte coube: corta no fim da área.
            let mut ls = pdf::linhas(&texto, BW - 1.6, 7.0, false);
            ls.truncate(maximo);
            if let Some(ultima) = ls.last_mut() {
                *ultima = format!(
                    "{}...",
                    ultima
                        .chars()
                        .take(ultima.chars().count().saturating_sub(4))
                        .collect::<String>()
                );
            }
            texto = ls.join("\n");
        }
        self.pagina.varias(
            BX + 0.8,
            self.y + 0.5,
            BW - 1.6,
            2.6,
            &texto,
            7.0,
            false,
            false,
        );
    }
}

/// PDF da nota autorizada; cancelada tem precedência sobre substituída.
pub fn gerar(xml: &[u8], cancelada: bool, substituida: bool) -> Res<Vec<u8>> {
    let mut d = Desenho {
        pagina: Pagina::nova(),
        dados: danfse_dados::ler(xml)?,
        y: 3.0,
        ate_5: ATE_5,
        ate_10: ATE_10,
    };
    let especial = d.especial();
    d.cabecalho();
    d.identificacao()?;
    if especial {
        d.grupo_de("issuer_especial", "issuer");
    } else {
        d.grupo("issuer");
    }
    d.pessoa(
        "taker",
        if especial {
            "ADQUIRENTE"
        } else {
            "TOMADOR / ADQUIRENTE"
        },
        !especial,
        "TXT_TAKER_NOT_IDENTIFIED",
    );
    let semdest = s(&d.dados, "dest_empty").to_string();
    d.pessoa("dest", "DESTINATÁRIO DA OPERAÇÃO", false, &semdest);
    d.pessoa(
        "intermed",
        "INTERMEDIÁRIO DA OPERAÇÃO",
        !especial,
        "TXT_INTERM_NOT_IDENTIFIED",
    );
    d.servico();
    if especial {
        d.imoveis();
        d.bens();
        d.condominios();
    } else if verdade(&d.dados["municipal_taxes"]["suppressed"]) {
        d.faixa(dominios()["TXT_NO_ISSQN"].as_str().unwrap_or(""));
    } else {
        d.grupo("municipal_taxes");
    }
    d.grupo("federal_taxes");
    d.grupo("ibscbs");
    if !verdade(&d.dados["simples_nacional"]["suppressed"]) {
        d.grupo("simples_nacional");
    }
    if especial {
        d.grupo_de("total_value_especial", "total_value");
    } else {
        d.grupo("total_value");
    }
    d.complementos();
    d.pagina
        .retangulo(2.0, 2.0, LARGURA - 4.0, ALTURA - 4.0, None, 0.353);
    if cancelada {
        d.pagina.marca("CANCELADA");
    } else if substituida {
        d.pagina.marca("SUBSTITUÍDA");
    }
    d.pagina.terminar()
}
