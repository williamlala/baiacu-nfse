//! Certificado A1 (.pfx): abrir com a senha e separar a chave privada, o certificado dela e os
//! demais da cadeia. O .pfx e a senha vêm sempre do banco cifrado (`segredos`) — não existe
//! arquivo de certificado em disco.
use p12_keystore::{Pkcs12Archive, error::Error as ErroPfx};
use rsa::RsaPrivateKey;
use rsa::pkcs1::EncodeRsaPrivateKey;
use rsa::pkcs8::DecodePrivateKey;
use sha2::{Digest, Sha256};
use x509_parser::prelude::*;

use crate::erro::{Erro, Res};

/// O que sai de um .pfx aberto.
#[derive(Clone)]
pub struct Material {
    pub chave: RsaPrivateKey,
    /// Certificado da chave (DER).
    pub cert_der: Vec<u8>,
    /// Os outros certificados do arquivo (cadeia), na ordem em que estão nele.
    pub adicionais_der: Vec<Vec<u8>>,
}

impl Material {
    /// Impressão digital SHA-256 do certificado, em hexadecimal.
    pub fn sha256(&self) -> String {
        hex::encode(Sha256::digest(&self.cert_der))
    }

    /// Chave privada em PEM (para o TLS). Fica só na memória e é apagada ao sair de uso.
    pub fn chave_pkcs1_pem(&self) -> Res<rsa::pkcs8::der::zeroize::Zeroizing<String>> {
        self.chave
            .to_pkcs1_pem(rsa::pkcs1::LineEnding::LF)
            .map_err(|e| Erro::valor(format!("chave privada: {e}")))
    }
}

fn chave_publica_do(cert_der: &[u8]) -> Option<Vec<u8>> {
    let (_, cert) = X509Certificate::from_der(cert_der).ok()?;
    Some(cert.public_key().subject_public_key.data.to_vec())
}

fn erro_ao_abrir_pfx(erro: ErroPfx) -> Erro {
    // O diagnóstico é do leitor PKCS#12. A senha e o arquivo nunca entram no log.
    crate::registro::aviso(
        "certificado",
        &format!("Falha ao abrir PFX (PKCS#12): {erro:?}"),
    );
    Erro::valor(match erro {
        ErroPfx::UnsupportedContentType
        | ErroPfx::UnsupportedCertificateType
        | ErroPfx::UnsupportedEncryptionScheme
        | ErroPfx::UnsupportedMacAlgorithm => {
            "Este formato ou criptografia do .pfx não é compatível com o Baiacu."
        }
        ErroPfx::DerError(_)
        | ErroPfx::InvalidVersion
        | ErroPfx::X509Error(_)
        | ErroPfx::InvalidLength
        | ErroPfx::InvalidParameters
        | ErroPfx::InvalidData => "O arquivo .pfx é inválido ou está danificado.",
        ErroPfx::InvalidPrivateKey => "O .pfx contém uma chave privada inválida.",
        ErroPfx::MacError(_) | ErroPfx::UnpadError | ErroPfx::Pkcs5Error(_) => {
            "Não foi possível abrir o .pfx. Confira a senha e se o arquivo está íntegro."
        }
        ErroPfx::IoError(_) => "Não foi possível ler o conteúdo do .pfx.",
    })
}

/// Abre o .pfx e extrai a chave e seu certificado.
///
/// Primeiro pelo leitor PKCS#12 em Rust; se ele recusar o arquivo, pelo OpenSSL embutido, que
/// também lê formatos que o primeiro não conhece (PBMAC1, 3DES dentro de PBES2, contagem de
/// iterações muito alta). Assim, todo .pfx que o Windows abre com a senha também abre aqui.
pub fn carregar_pfx(pfx: &[u8], senha: &str) -> Res<Material> {
    let erro = match Pkcs12Archive::from_pkcs12(pfx, senha) {
        Ok(arquivo) => {
            let Some(bolsa) = arquivo.keys.first() else {
                return Err(Erro::valor(
                    "O .pfx não contém chave privada + certificado válidos.",
                ));
            };
            let chave = RsaPrivateKey::from_pkcs8_der(bolsa.key.as_der())
                .map_err(|_| Erro::valor("O .pfx não contém uma chave privada RSA válida."))?;
            let certs = arquivo.certs.iter().map(|c| c.cert.as_der().to_vec()).collect();
            return montar_material(chave, certs);
        }
        Err(erro) => erro,
    };
    match pelo_openssl(pfx, senha) {
        Ok(material) => {
            crate::registro::aviso(
                "certificado",
                &format!("PFX aberto pelo OpenSSL (o leitor PKCS#12 recusou: {erro:?})"),
            );
            Ok(material)
        }
        Err(segundo) => {
            crate::registro::aviso(
                "certificado",
                &format!("O OpenSSL também não abriu o PFX: {segundo}"),
            );
            // O OpenSSL leu o formato, mas a conferência da senha falhou.
            if segundo.contains("mac verify failure") {
                crate::registro::aviso("certificado", &format!("Leitor PKCS#12: {erro:?}"));
                return Err(Erro::valor(
                    "Não foi possível abrir o .pfx. Confira a senha e se o arquivo está íntegro.",
                ));
            }
            Err(erro_ao_abrir_pfx(erro))
        }
    }
}

/// Separa o certificado da chave (o que tem a mesma chave pública) dos demais da cadeia.
fn montar_material(chave: RsaPrivateKey, certs: Vec<Vec<u8>>) -> Res<Material> {
    let publica = {
        use rsa::pkcs1::EncodeRsaPublicKey;
        rsa::RsaPublicKey::from(&chave)
            .to_pkcs1_der()
            .map_err(|e| Erro::valor(format!("chave pública: {e}")))?
            .as_bytes()
            .to_vec()
    };
    let pos = certs
        .iter()
        .position(|c| chave_publica_do(c).is_some_and(|p| p == publica))
        .ok_or_else(|| {
            Erro::valor("PFX carregado, mas não encontrei chave privada + certificado.")
        })?;
    let mut adicionais = certs;
    let cert_der = adicionais.remove(pos);
    Ok(Material {
        chave,
        cert_der,
        adicionais_der: adicionais,
    })
}

/// Segundo leitor: o OpenSSL embutido. O texto do erro vai só para o log (nunca a senha).
fn pelo_openssl(pfx: &[u8], senha: &str) -> Result<Material, String> {
    use openssl::pkcs12::Pkcs12;
    let aberto = Pkcs12::from_der(pfx)
        .and_then(|p| p.parse2(senha))
        .map_err(|e| e.to_string())?;
    let pkey = aberto.pkey.ok_or("sem chave privada")?;
    let pkcs8 = rsa::pkcs8::der::zeroize::Zeroizing::new(
        pkey.private_key_to_pkcs8().map_err(|e| e.to_string())?,
    );
    let chave = RsaPrivateKey::from_pkcs8_der(&pkcs8).map_err(|e| format!("chave RSA: {e}"))?;
    let mut certs = Vec::new();
    if let Some(c) = aberto.cert {
        certs.push(c.to_der().map_err(|e| e.to_string())?);
    }
    for c in aberto.ca.iter().flatten() {
        certs.push(c.to_der().map_err(|e| e.to_string())?);
    }
    montar_material(chave, certs).map_err(|e| e.to_string())
}

// ------------------------------------------------------------------------------- //
// O que se lê de um certificado
// ------------------------------------------------------------------------------- //
/// Nome curto de cada atributo do titular (os demais saem pelo número do OID).
fn nome_do_atributo(oid: &str) -> Option<&'static str> {
    Some(match oid {
        "2.5.4.3" => "CN",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.6" => "C",
        "2.5.4.9" => "STREET",
        "0.9.2342.19200300.100.1.25" => "DC",
        "0.9.2342.19200300.100.1.1" => "UID",
        _ => return None,
    })
}

fn escapar_dn(valor: &str) -> String {
    if valor.is_empty() {
        return String::new();
    }
    let mut r = String::with_capacity(valor.len() + 4);
    for c in valor.chars() {
        match c {
            '\\' | '"' | '+' | ',' | ';' | '<' | '>' => {
                r.push('\\');
                r.push(c);
            }
            '\0' => r.push_str("\\00"),
            c => r.push(c),
        }
    }
    if r.starts_with('#') || r.starts_with(' ') {
        r.insert(0, '\\');
    }
    if r.ends_with(' ') {
        r.insert(r.len() - 1, '\\');
    }
    r
}

/// Dados de um certificado para mostrar e conferir.
#[derive(Debug, Clone, Default)]
pub struct Titular {
    /// O titular por extenso, no formato RFC 4514 ("CN=…,OU=…,O=…,C=BR").
    pub sujeito: String,
    /// O nome comum (CN), se houver.
    pub nome_comum: Option<String>,
    /// Validade: início e fim, em segundos desde 1970 (UTC).
    pub de: i64,
    pub ate: i64,
}

pub fn titular(cert_der: &[u8]) -> Res<Titular> {
    let (_, cert) =
        X509Certificate::from_der(cert_der).map_err(|_| Erro::valor("Certificado inválido."))?;
    let mut partes: Vec<String> = Vec::new();
    let mut nome_comum = None;
    for rdn in cert.subject().iter_rdn() {
        let mut atributos: Vec<String> = Vec::new();
        for a in rdn.iter() {
            let oid = a.attr_type().to_id_string();
            let valor = a
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|_| String::from_utf8_lossy(a.attr_value().data).into_owned());
            if oid == "2.5.4.3" && nome_comum.is_none() {
                nome_comum = Some(valor.clone());
            }
            let nome = nome_do_atributo(&oid).map(str::to_string).unwrap_or(oid);
            atributos.push(format!("{nome}={}", escapar_dn(&valor)));
        }
        partes.push(atributos.join("+"));
    }
    partes.reverse();
    Ok(Titular {
        sujeito: partes.join(","),
        nome_comum,
        de: cert.validity().not_before.timestamp(),
        ate: cert.validity().not_after.timestamp(),
    })
}

#[cfg(test)]
mod testes_formatos_pfx {
    use openssl::{asn1::Asn1Time, hash::MessageDigest, nid::Nid, pkcs12::Pkcs12, pkey::PKey, rsa::Rsa, x509::{X509, X509NameBuilder}};

    fn pfx(ajustar: impl FnOnce(&mut openssl::pkcs12::Pkcs12Builder)) -> Vec<u8> {
        let chave = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        let mut nome = X509NameBuilder::new().unwrap();
        nome.append_entry_by_text("CN", "TESTE:12345678000195").unwrap();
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
    fn abre_formatos_que_o_leitor_em_rust_recusa() {
        // 3DES dentro de PBES2 e iterações acima do limite do leitor em Rust: só o OpenSSL lê.
        let des3 = pfx(|b| {
            b.key_algorithm(Nid::DES_EDE3_CBC).cert_algorithm(Nid::DES_EDE3_CBC);
        });
        let iter = pfx(|b| {
            b.key_iter(1_100_000).mac_iter(1_100_000);
        });
        for arquivo in [des3, iter] {
            assert!(p12_keystore::Pkcs12Archive::from_pkcs12(&arquivo, "Teste@123").is_err());
            assert!(super::carregar_pfx(&arquivo, "Teste@123").is_ok());
            let e = super::carregar_pfx(&arquivo, "errada").err().unwrap().to_string();
            assert!(e.contains("Confira a senha"), "{e}");
        }
        // Formato comum continua pelo leitor em Rust; senha com espaço nas pontas é respeitada.
        let comum = pfx(|_| {});
        assert!(super::carregar_pfx(&comum, "Teste@123").is_ok());
        assert!(super::carregar_pfx(&comum, " Teste@123").is_err());
    }
}
