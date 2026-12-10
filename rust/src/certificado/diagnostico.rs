//! O que se lê de um PKCS#12 sem a senha: codificação, integridade e cifras das bolsas.
//! Serve ao log e às mensagens de erro. Nada aqui decide se o arquivo é aceito.
use std::borrow::Cow;

const PROFUNDIDADE: usize = 24;
const MAX_ITENS: usize = 512;

const SEQUENCIA: u32 = 16;
const INTEIRO: u32 = 2;
const OCTETOS: u32 = 4;
const OID: u32 = 6;

const DADOS: &str = "1.2.840.113549.1.7.1";
const ASSINADO: &str = "1.2.840.113549.1.7.2";
const ENVELOPADO: &str = "1.2.840.113549.1.7.3";
const CIFRADO: &str = "1.2.840.113549.1.7.6";
const PBES2: &str = "1.2.840.113549.1.5.13";
const PBKDF2: &str = "1.2.840.113549.1.5.12";
const PBMAC1: &str = "1.2.840.113549.1.5.14";
const SCRYPT: &str = "1.3.6.1.4.1.11591.4.11";

/// Proteção do arquivo, descrita sem a senha.
pub(crate) struct Protecao {
    pub pbmac1: bool,
    /// Tudo, para o log.
    pub texto: String,
    /// Só integridade e cifras, para a mensagem ao usuário.
    pub algoritmos: String,
}

/// Uma linha: versão, codificação, integridade e cifras das bolsas.
pub(crate) fn protecao(pfx: &[u8]) -> Protecao {
    let mut a = Analise::default();
    let lido = a.pfx(pfx);
    let mut partes = vec![format!(
        "PKCS#12{}, {}, {} bytes",
        a.versao.map(|v| format!(" v{v}")).unwrap_or_default(),
        if a.ber { "BER" } else { "DER" },
        pfx.len()
    )];
    if lido.is_none() {
        partes.push("estrutura ilegível".to_owned());
    }
    if let Some(integridade) = a.integridade {
        partes.push(format!("integridade: {integridade}"));
    }
    if !a.bolsas.is_empty() {
        partes.push(format!("bolsas: {}", agrupar(&a.bolsas)));
    }
    if a.aninhadas > 0 {
        partes.push(format!("{} bolsa(s) aninhada(s)", a.aninhadas));
    }
    let algoritmos = partes[1..].join("; ");
    Protecao {
        pbmac1: a.pbmac1,
        texto: partes.join("; "),
        algoritmos,
    }
}

/// "a · b ×2 · c", na ordem em que apareceram.
fn agrupar(itens: &[String]) -> String {
    let mut vistos: Vec<(&str, usize)> = Vec::new();
    for item in itens {
        match vistos.iter_mut().find(|(t, _)| *t == item) {
            Some((_, n)) => *n += 1,
            None => vistos.push((item, 1)),
        }
    }
    vistos
        .iter()
        .map(|(t, n)| if *n > 1 { format!("{t} ×{n}") } else { (*t).to_owned() })
        .collect::<Vec<_>>()
        .join(" · ")
}

#[derive(Clone, Copy)]
struct Tlv<'a> {
    classe: u8,
    construido: bool,
    tag: u32,
    conteudo: &'a [u8],
    indefinido: bool,
}

impl Tlv<'_> {
    fn universal(&self, tag: u32) -> bool {
        self.classe == 0 && self.tag == tag
    }

    fn contexto(&self, tag: u32) -> bool {
        self.classe == 2 && self.tag == tag && self.construido
    }
}

/// Um TLV em BER: aceita comprimento indefinido, que termina no fim de conteúdo 00 00.
fn ler(dados: &[u8], prof: usize) -> Option<(Tlv<'_>, &[u8])> {
    if prof > PROFUNDIDADE {
        return None;
    }
    let (&b, mut resto) = dados.split_first()?;
    let classe = b >> 6;
    let construido = b & 0x20 != 0;
    let mut tag = u32::from(b & 0x1f);
    if tag == 0x1f {
        tag = 0;
        let mut bytes = 0;
        loop {
            let (&c, r) = resto.split_first()?;
            resto = r;
            bytes += 1;
            if bytes > 4 {
                return None;
            }
            tag = (tag << 7) | u32::from(c & 0x7f);
            if c & 0x80 == 0 {
                break;
            }
        }
    }
    let (&l, r) = resto.split_first()?;
    resto = r;
    if l == 0x80 {
        if !construido {
            return None;
        }
        let inicio = resto;
        let mut atual = resto;
        loop {
            if let [0, 0, depois @ ..] = atual {
                let usado = inicio.len() - atual.len();
                let tlv = Tlv {
                    classe,
                    construido,
                    tag,
                    conteudo: &inicio[..usado],
                    indefinido: true,
                };
                return Some((tlv, depois));
            }
            let (_, depois) = ler(atual, prof + 1)?;
            atual = depois;
        }
    }
    let tamanho = if l < 0x80 {
        usize::from(l)
    } else {
        let n = usize::from(l & 0x7f);
        if n > 4 || resto.len() < n {
            return None;
        }
        let (bytes, r) = resto.split_at(n);
        resto = r;
        bytes.iter().fold(0usize, |t, &b| (t << 8) | usize::from(b))
    };
    if resto.len() < tamanho {
        return None;
    }
    let (conteudo, depois) = resto.split_at(tamanho);
    let tlv = Tlv {
        classe,
        construido,
        tag,
        conteudo,
        indefinido: false,
    };
    Some((tlv, depois))
}

fn filhos<'a>(t: &Tlv<'a>, prof: usize) -> Option<Vec<Tlv<'a>>> {
    if !t.construido {
        return None;
    }
    let mut itens = Vec::new();
    let mut resto = t.conteudo;
    while !resto.is_empty() {
        if itens.len() >= MAX_ITENS {
            return None;
        }
        let (item, r) = ler(resto, prof + 1)?;
        itens.push(item);
        resto = r;
    }
    Some(itens)
}

fn sequencia<'a>(t: &Tlv<'a>, prof: usize) -> Option<Vec<Tlv<'a>>> {
    if !t.universal(SEQUENCIA) {
        return None;
    }
    filhos(t, prof)
}

fn oid(t: &Tlv<'_>) -> Option<String> {
    let b = t.conteudo;
    if !t.universal(OID) || t.construido || b.is_empty() || b.len() > 64 || b[b.len() - 1] & 0x80 != 0 {
        return None;
    }
    let mut partes: Vec<u64> = Vec::new();
    let mut v: u64 = 0;
    for &c in b {
        if v > (u64::MAX >> 7) {
            return None;
        }
        v = (v << 7) | u64::from(c & 0x7f);
        if c & 0x80 == 0 {
            partes.push(v);
            v = 0;
        }
    }
    let primeiro = partes[0];
    let (x, y) = match primeiro {
        0..40 => (0, primeiro),
        40..80 => (1, primeiro - 40),
        _ => (2, primeiro - 80),
    };
    let mut s = format!("{x}.{y}");
    for p in &partes[1..] {
        s.push('.');
        s.push_str(&p.to_string());
    }
    Some(s)
}

fn inteiro(t: &Tlv<'_>) -> Option<u64> {
    let b = t.conteudo;
    if !t.universal(INTEIRO) || t.construido || b.is_empty() || b[0] & 0x80 != 0 {
        return None;
    }
    let b = if b.len() > 1 && b[0] == 0 { &b[1..] } else { b };
    if b.len() > 8 {
        return None;
    }
    Some(b.iter().fold(0u64, |t, &x| (t << 8) | u64::from(x)))
}

/// AlgorithmIdentifier: o OID e os parâmetros, se houver.
fn algoritmo<'a>(t: &Tlv<'a>, prof: usize) -> Option<(String, Option<Tlv<'a>>)> {
    let itens = sequencia(t, prof)?;
    Some((oid(itens.first()?)?, itens.get(1).copied()))
}

fn nome(oid: &str) -> Option<&'static str> {
    Some(match oid {
        // resumos
        "1.3.14.3.2.26" => "SHA-1",
        "2.16.840.1.101.3.4.2.4" => "SHA-224",
        "2.16.840.1.101.3.4.2.1" => "SHA-256",
        "2.16.840.1.101.3.4.2.2" => "SHA-384",
        "2.16.840.1.101.3.4.2.3" => "SHA-512",
        "2.16.840.1.101.3.4.2.5" => "SHA-512/224",
        "2.16.840.1.101.3.4.2.6" => "SHA-512/256",
        "1.2.840.113549.2.5" => "MD5",
        "1.2.643.7.1.1.2.2" => "GOST 34.11-2012 256",
        "1.2.643.7.1.1.2.3" => "GOST 34.11-2012 512",
        // HMAC (PRF do PBKDF2 e PBMAC1)
        "1.2.840.113549.2.7" => "HMAC-SHA-1",
        "1.2.840.113549.2.8" => "HMAC-SHA-224",
        "1.2.840.113549.2.9" => "HMAC-SHA-256",
        "1.2.840.113549.2.10" => "HMAC-SHA-384",
        "1.2.840.113549.2.11" => "HMAC-SHA-512",
        "1.2.840.113549.2.12" => "HMAC-SHA-512/224",
        "1.2.840.113549.2.13" => "HMAC-SHA-512/256",
        // cifras do PBES2
        "2.16.840.1.101.3.4.1.2" => "AES-128-CBC",
        "2.16.840.1.101.3.4.1.22" => "AES-192-CBC",
        "2.16.840.1.101.3.4.1.42" => "AES-256-CBC",
        "2.16.840.1.101.3.4.1.6" => "AES-128-GCM",
        "2.16.840.1.101.3.4.1.26" => "AES-192-GCM",
        "2.16.840.1.101.3.4.1.46" => "AES-256-GCM",
        "1.2.840.113549.3.7" => "3DES-CBC",
        "1.3.14.3.2.7" => "DES-CBC",
        "1.2.840.113549.3.2" => "RC2-CBC",
        "1.2.410.200004.1.4" => "SEED-CBC",
        "1.2.392.200011.61.1.1.1.2" => "Camellia-128-CBC",
        "1.2.392.200011.61.1.1.1.4" => "Camellia-256-CBC",
        // PBE do PKCS#12 e PBES1 do PKCS#5
        "1.2.840.113549.1.12.1.1" => "pbeWithSHAAnd128BitRC4",
        "1.2.840.113549.1.12.1.2" => "pbeWithSHAAnd40BitRC4",
        "1.2.840.113549.1.12.1.3" => "pbeWithSHAAnd3-KeyTripleDES-CBC",
        "1.2.840.113549.1.12.1.4" => "pbeWithSHAAnd2-KeyTripleDES-CBC",
        "1.2.840.113549.1.12.1.5" => "pbeWithSHAAnd128BitRC2-CBC",
        "1.2.840.113549.1.12.1.6" => "pbeWithSHAAnd40BitRC2-CBC",
        "1.2.840.113549.1.5.1" => "pbeWithMD2AndDES-CBC",
        "1.2.840.113549.1.5.3" => "pbeWithMD5AndDES-CBC",
        "1.2.840.113549.1.5.4" => "pbeWithMD2AndRC2-CBC",
        "1.2.840.113549.1.5.6" => "pbeWithMD5AndRC2-CBC",
        "1.2.840.113549.1.5.10" => "pbeWithSHA1AndDES-CBC",
        "1.2.840.113549.1.5.11" => "pbeWithSHA1AndRC2-CBC",
        _ => return None,
    })
}

fn nome_ou_oid(oid: &str) -> String {
    nome(oid).map(str::to_owned).unwrap_or_else(|| format!("OID {oid}"))
}

#[derive(Default)]
struct Analise {
    versao: Option<u64>,
    ber: bool,
    pbmac1: bool,
    integridade: Option<String>,
    bolsas: Vec<String>,
    aninhadas: usize,
}

impl Analise {
    fn ver(&mut self, t: &Tlv<'_>) {
        self.ber |= t.indefinido;
    }

    /// OCTET STRING primitivo ou, em BER, construído por partes.
    fn octetos<'a>(&mut self, t: &Tlv<'a>, prof: usize) -> Option<Cow<'a, [u8]>> {
        self.ver(t);
        if !t.universal(OCTETOS) {
            return None;
        }
        if !t.construido {
            return Some(Cow::Borrowed(t.conteudo));
        }
        self.ber = true;
        let mut todos = Vec::new();
        for parte in filhos(t, prof)? {
            todos.extend_from_slice(&self.octetos(&parte, prof + 1)?);
            if todos.len() > super::MAX_PFX {
                return None;
            }
        }
        Some(Cow::Owned(todos))
    }

    // PFX ::= SEQUENCE { version INTEGER, authSafe ContentInfo, macData MacData OPTIONAL }
    fn pfx(&mut self, dados: &[u8]) -> Option<()> {
        let (raiz, _) = ler(dados, 0)?;
        self.ver(&raiz);
        let itens = sequencia(&raiz, 0)?;
        self.versao = inteiro(itens.first()?);
        let auth = itens.get(1)?;
        self.ver(auth);
        let info = sequencia(auth, 1)?;
        let tipo = oid(info.first()?)?;
        match itens.get(2) {
            Some(mac) => self.integridade = Some(self.mac(mac, 1).unwrap_or_else(|| "MAC ilegível".to_owned())),
            None if tipo == ASSINADO => self.integridade = Some("assinatura digital (modo de chave pública)".to_owned()),
            None => self.integridade = Some("sem MAC".to_owned()),
        }
        if tipo != DADOS {
            if tipo != ASSINADO {
                self.bolsas.push(format!("conteúdo OID {tipo}"));
            }
            return Some(());
        }
        let conteudo = info.get(1).filter(|t| t.contexto(0))?;
        self.ver(conteudo);
        let interno = filhos(conteudo, 2)?.into_iter().next()?;
        let bytes = self.octetos(&interno, 3)?;
        self.autenticados(&bytes)
    }

    // MacData ::= SEQUENCE { mac DigestInfo, macSalt OCTET STRING, iterations INTEGER DEFAULT 1 }
    fn mac(&mut self, t: &Tlv<'_>, prof: usize) -> Option<String> {
        self.ver(t);
        let itens = sequencia(t, prof)?;
        let resumo = sequencia(itens.first()?, prof + 1)?;
        let (alg, params) = algoritmo(resumo.first()?, prof + 2)?;
        if alg == PBMAC1 {
            self.pbmac1 = true;
            // PBMAC1-params ::= SEQUENCE { keyDerivationFunc, messageAuthScheme }
            let detalhe = params
                .and_then(|p| sequencia(&p, prof + 3))
                .and_then(|p| {
                    let (kdf, kdf_params) = algoritmo(p.first()?, prof + 4)?;
                    let (esquema, _) = algoritmo(p.get(1)?, prof + 4)?;
                    let kdf = if kdf == PBKDF2 {
                        pbkdf2(kdf_params, prof + 5)?
                    } else {
                        nome_ou_oid(&kdf)
                    };
                    Some(format!("{}, {kdf}", nome_ou_oid(&esquema)))
                })
                .unwrap_or_else(|| "parâmetros ilegíveis".to_owned());
            return Some(format!("PBMAC1 ({detalhe})"));
        }
        let iteracoes = itens.get(2).and_then(inteiro).unwrap_or(1);
        Some(format!("MAC HMAC com {}, {iteracoes} iterações", nome_ou_oid(&alg)))
    }

    // AuthenticatedSafe ::= SEQUENCE OF ContentInfo
    fn autenticados(&mut self, dados: &[u8]) -> Option<()> {
        let (seq, _) = ler(dados, 4)?;
        self.ver(&seq);
        for info in sequencia(&seq, 4)? {
            self.ver(&info);
            let partes = sequencia(&info, 5)?;
            let tipo = oid(partes.first()?)?;
            let Some(conteudo) = partes.get(1).filter(|t| t.contexto(0)) else {
                self.bolsas.push("conteúdo vazio".to_owned());
                continue;
            };
            self.ver(conteudo);
            let interno = filhos(conteudo, 6)?.into_iter().next()?;
            match tipo.as_str() {
                DADOS => {
                    let bytes = self.octetos(&interno, 7)?;
                    let (bolsas, _) = ler(&bytes, 8)?;
                    self.bolsas(&bolsas, 8)?;
                }
                // EncryptedData ::= SEQUENCE { version, EncryptedContentInfo }
                // EncryptedContentInfo ::= SEQUENCE { contentType, contentEncryptionAlgorithm, [0] }
                CIFRADO => {
                    let cifra = sequencia(&interno, 7)
                        .and_then(|d| sequencia(d.get(1)?, 8))
                        .and_then(|c| c.get(1).map(|a| cifra(a, 9)))
                        .unwrap_or_else(|| "algoritmo ilegível".to_owned());
                    self.bolsas.push(format!("bolsas cifradas com {cifra}"));
                }
                ENVELOPADO => self.bolsas.push("bolsas envelopadas (chave pública)".to_owned()),
                outro => self.bolsas.push(format!("conteúdo OID {outro}")),
            }
        }
        Some(())
    }

    // SafeContents ::= SEQUENCE OF SafeBag
    // SafeBag ::= SEQUENCE { bagId OID, bagValue [0] EXPLICIT, bagAttributes SET OPTIONAL }
    fn bolsas(&mut self, seq: &Tlv<'_>, prof: usize) -> Option<()> {
        self.ver(seq);
        for bolsa in sequencia(seq, prof)? {
            self.ver(&bolsa);
            let partes = sequencia(&bolsa, prof + 1)?;
            let id = oid(partes.first()?)?;
            let valor = partes
                .get(1)
                .filter(|t| t.contexto(0))
                .and_then(|v| filhos(v, prof + 2)?.into_iter().next());
            let texto = match id.as_str() {
                "1.2.840.113549.1.12.10.1.1" => "chave sem cifra".to_owned(),
                // EncryptedPrivateKeyInfo ::= SEQUENCE { encryptionAlgorithm, encryptedData }
                "1.2.840.113549.1.12.10.1.2" => {
                    let cifra = valor
                        .and_then(|v| sequencia(&v, prof + 3))
                        .and_then(|v| v.first().map(|a| cifra(a, prof + 4)))
                        .unwrap_or_else(|| "algoritmo ilegível".to_owned());
                    format!("chave cifrada com {cifra}")
                }
                "1.2.840.113549.1.12.10.1.3" => "certificado sem cifra".to_owned(),
                "1.2.840.113549.1.12.10.1.4" => "lista de revogação".to_owned(),
                "1.2.840.113549.1.12.10.1.5" => "segredo".to_owned(),
                "1.2.840.113549.1.12.10.1.6" => {
                    self.aninhadas += 1;
                    if let Some(interna) = valor {
                        self.bolsas(&interna, prof + 3)?;
                    }
                    continue;
                }
                outro => format!("bolsa OID {outro}"),
            };
            self.bolsas.push(texto);
        }
        Some(())
    }
}

/// Nome da cifra de uma bolsa, com as iterações quando o algoritmo as informa.
fn cifra(alg: &Tlv<'_>, prof: usize) -> String {
    let Some((oid, params)) = algoritmo(alg, prof) else {
        return "algoritmo ilegível".to_owned();
    };
    if oid == PBES2 {
        return pbes2(params, prof + 1).unwrap_or_else(|| "PBES2 com parâmetros ilegíveis".to_owned());
    }
    // PKCS12PBEParams e PBEParameter ::= SEQUENCE { salt OCTET STRING, iterations INTEGER }
    let iteracoes = params
        .and_then(|p| sequencia(&p, prof + 1))
        .and_then(|p| p.get(1).and_then(inteiro))
        .map(|n| format!(", {n} iterações"))
        .unwrap_or_default();
    format!("{}{iteracoes}", nome_ou_oid(&oid))
}

// PBES2-params ::= SEQUENCE { keyDerivationFunc, encryptionScheme }
fn pbes2(params: Option<Tlv<'_>>, prof: usize) -> Option<String> {
    let p = sequencia(&params?, prof)?;
    let (kdf, kdf_params) = algoritmo(p.first()?, prof + 1)?;
    let (esquema, _) = algoritmo(p.get(1)?, prof + 1)?;
    let kdf = match kdf.as_str() {
        PBKDF2 => pbkdf2(kdf_params, prof + 2)?,
        SCRYPT => "scrypt".to_owned(),
        outro => nome_ou_oid(outro),
    };
    Some(format!("PBES2 ({kdf}, {})", nome_ou_oid(&esquema)))
}

// PBKDF2-params ::= SEQUENCE { salt, iterationCount, keyLength OPTIONAL, prf DEFAULT hmacWithSHA1 }
fn pbkdf2(params: Option<Tlv<'_>>, prof: usize) -> Option<String> {
    let p = sequencia(&params?, prof)?;
    let iteracoes = p.get(1).and_then(inteiro)?;
    let prf = p
        .iter()
        .skip(2)
        .find(|t| t.universal(SEQUENCIA))
        .and_then(|t| algoritmo(t, prof + 1))
        .map(|(oid, _)| nome_ou_oid(&oid))
        .unwrap_or_else(|| "HMAC-SHA-1".to_owned());
    Some(format!("PBKDF2 {prf}, {iteracoes} iterações"))
}

#[cfg(test)]
mod testes {
    use openssl::{
        asn1::Asn1Time,
        hash::MessageDigest,
        nid::Nid,
        pkcs12::Pkcs12,
        pkey::PKey,
        rsa::Rsa,
        x509::{X509, X509NameBuilder},
    };

    fn arquivo(ajustar: impl FnOnce(&mut openssl::pkcs12::Pkcs12Builder)) -> Vec<u8> {
        let chave = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut nome = X509NameBuilder::new().unwrap();
        nome.append_entry_by_text("CN", "TESTE").unwrap();
        let nome = nome.build();
        let mut c = X509::builder().unwrap();
        c.set_version(2).unwrap();
        c.set_subject_name(&nome).unwrap();
        c.set_issuer_name(&nome).unwrap();
        c.set_pubkey(&chave).unwrap();
        c.set_not_before(&Asn1Time::days_from_now(0).unwrap()).unwrap();
        c.set_not_after(&Asn1Time::days_from_now(30).unwrap()).unwrap();
        c.sign(&chave, MessageDigest::sha256()).unwrap();
        let mut b = Pkcs12::builder();
        b.name("teste").pkey(&chave).cert(&c.build());
        ajustar(&mut b);
        b.build2("Teste@123").unwrap().to_der().unwrap()
    }

    #[test]
    fn descreve_cifras_e_mac_sem_a_senha() {
        let padrao = super::protecao(&arquivo(|_| {}));
        assert!(padrao.texto.starts_with("PKCS#12 v3, DER, "), "{}", padrao.texto);
        assert!(padrao.texto.contains("integridade: MAC HMAC com SHA-256, 2048 iterações"), "{}", padrao.texto);
        assert!(
            padrao.texto.contains("chave cifrada com PBES2 (PBKDF2 HMAC-SHA-256, 2048 iterações, AES-256-CBC)"),
            "{}",
            padrao.texto
        );
        assert!(padrao.texto.contains("bolsas cifradas com PBES2"), "{}", padrao.texto);
        assert!(!padrao.pbmac1);

        let antigo = super::protecao(&arquivo(|b| {
            b.key_algorithm(Nid::PBE_WITHSHA1AND3_KEY_TRIPLEDES_CBC)
                .cert_algorithm(Nid::PBE_WITHSHA1AND3_KEY_TRIPLEDES_CBC)
                .mac_md(MessageDigest::sha1())
                .key_iter(4000);
        }));
        assert!(antigo.texto.contains("MAC HMAC com SHA-1"), "{}", antigo.texto);
        assert!(antigo.texto.contains("chave cifrada com pbeWithSHAAnd3-KeyTripleDES-CBC, 4000 iterações"), "{}", antigo.texto);
        assert!(antigo.texto.contains("bolsas cifradas com pbeWithSHAAnd3-KeyTripleDES-CBC, 4000 iterações"), "{}", antigo.texto);
    }

    #[test]
    fn le_comprimento_indefinido_e_recusa_lixo_sem_entrar_em_panico() {
        // SEQUENCE indefinida { INTEGER 3 } 00 00
        let (t, resto) = super::ler(&[0x30, 0x80, 0x02, 0x01, 0x03, 0x00, 0x00, 0xff], 0).unwrap();
        assert!(t.indefinido);
        assert_eq!(resto, &[0xff]);
        assert_eq!(super::inteiro(&super::filhos(&t, 0).unwrap()[0]), Some(3));
        let lixos: [&[u8]; 5] = [
            b"",
            &[0x30],
            &[0x30, 0x84, 0xff, 0xff, 0xff, 0xff],
            &[0x30, 0x80, 0x30, 0x80],
            &[0x04, 0x80, 0, 0],
        ];
        for lixo in lixos {
            let p = super::protecao(lixo);
            assert!(p.texto.contains("estrutura ilegível"), "{}", p.texto);
        }
        // Aninhamento além do limite não estoura a pilha.
        let mut fundo = Vec::new();
        for _ in 0..2000 {
            fundo.extend_from_slice(&[0x30, 0x80]);
        }
        assert!(super::protecao(&fundo).texto.contains("estrutura ilegível"));
    }
}
