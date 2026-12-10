//! Leitura de certificados PKCS#12 para diagnóstico e assinatura fiscal.
use openssl::{
    error::ErrorStack,
    pkcs12::Pkcs12,
    pkey::{Id, PKey, Private},
    stack::Stack,
    x509::{X509, X509VerifyResult},
};
use p12_keystore::{Pkcs12Archive, error::Error as ErroPfx};
use rsa::PrivateKey as RsaPrivateKey;
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey, der::zeroize::Zeroizing};
use sha2::{Digest, Sha256};
use x509_parser::prelude::*;

use crate::erro::{Erro, Res};

mod diagnostico;
mod openssl_pfx;
#[cfg(windows)]
mod windows;

pub(crate) use diagnostico::protecao;

/// O que sai de um .pfx aberto.
#[derive(Clone)]
pub struct Material {
    pub chave: RsaPrivateKey,
    /// Certificado da chave (DER).
    pub cert_der: Vec<u8>,
    /// Intermediários do titular, do mais próximo ao mais distante.
    pub adicionais_der: Vec<Vec<u8>>,
}

impl Material {
    /// Impressão digital SHA-256 do certificado, em hexadecimal.
    pub fn sha256(&self) -> String {
        hex::encode(Sha256::digest(&self.cert_der))
    }

    /// Converte em memória, sem gerar um PEM da chave privada.
    pub fn chave_openssl(&self) -> Res<PKey<Private>> {
        let der = self
            .chave
            .to_pkcs8_der()
            .map_err(|e| Erro::valor(format!("chave privada: {e}")))?;
        PKey::private_key_from_pkcs8(der.as_bytes())
            .map_err(|_| Erro::valor("Não foi possível preparar a chave privada RSA."))
    }

    /// Persiste apenas o par escolhido quando o arquivo continha várias identidades.
    pub fn empacotar(&self, senha: &str) -> Res<Zeroizing<Vec<u8>>> {
        let chave = self.chave_openssl()?;
        let exportar = || -> Result<_, ErrorStack> {
            let mut cadeia = Stack::new()?;
            for der in &self.adicionais_der {
                cadeia.push(X509::from_der(der)?)?;
            }
            let cert = X509::from_der(&self.cert_der)?;
            let mut b = Pkcs12::builder();
            b.pkey(&chave).cert(&cert).ca(cadeia);
            b.build2(senha)?.to_der().map(Zeroizing::new)
        };
        exportar().map_err(|_| Erro::valor("Não foi possível guardar a identidade selecionada."))
    }
}

pub(crate) const MAX_PFX: usize = 16 * 1024 * 1024;
const MAX_BOLSAS: usize = 128;

pub(crate) struct Identidade {
    pub der: Vec<u8>,
    chave: Option<RsaPrivateKey>,
}

pub(crate) struct ArquivoA1 {
    pub identidades: Vec<Identidade>,
    certs: Vec<Vec<u8>>,
    pub leitor: Leitor,
}

/// Qual leitor abriu o arquivo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Leitor {
    OpenSsl,
    Rust,
    /// Só depois de normalizado pelo Windows (PFXImportCertStore).
    Windows,
}

impl Leitor {
    pub fn nome(self) -> &'static str {
        match self {
            Leitor::OpenSsl => "OpenSSL",
            Leitor::Rust => "leitor em Rust",
            Leitor::Windows => "leitor nativo do Windows",
        }
    }
}

/// Margem para o relógio do computador um pouco atrasado em relação à certificadora.
const FOLGA_INICIO_VALIDADE: i64 = 15 * 60;

impl Identidade {
    pub fn fiscal(&self) -> bool {
        self.chave.is_some()
    }

    pub fn sha256(&self) -> String {
        hex::encode(Sha256::digest(&self.der))
    }

    pub fn algoritmo(&self) -> Res<String> {
        let (_, cert) = X509Certificate::from_der(&self.der)
            .map_err(|_| Erro::valor("Certificado inválido."))?;
        Ok(nome_da_chave(&cert))
    }

    /// Tamanho da chave pública em bits (0 quando o certificado não informa).
    pub fn bits(&self) -> usize {
        X509Certificate::from_der(&self.der).map_or(0, |(_, cert)| bits_da_chave(&cert))
    }

    /// Por que esta identidade não pode assinar a NFS-e nem autenticar na SEFIN. `None`: apta.
    /// `agora` em segundos desde 1970 (UTC).
    pub fn impedimento(&self, agora: i64) -> Option<String> {
        let Ok((_, cert)) = X509Certificate::from_der(&self.der) else {
            return Some("O certificado é inválido.".to_owned());
        };
        if self.chave.is_none() {
            return Some(format!(
                "Certificado reconhecido ({}). Para emitir pelo Baiacu, use uma chave RSA compatível.",
                nome_da_chave(&cert)
            ));
        }
        let bits = bits_da_chave(&cert);
        if bits < 2048 {
            return Some(format!(
                "A chave RSA deste certificado tem {bits} bits. A NFS-e exige pelo menos 2048."
            ));
        }
        let validade = cert.validity();
        if validade.not_after.timestamp() < agora {
            return Some(format!(
                "O certificado venceu em {}.",
                data_local(validade.not_after.timestamp())
            ));
        }
        if validade.not_before.timestamp() > agora + FOLGA_INICIO_VALIDADE {
            return Some(format!(
                "O certificado só vale a partir de {}. Confira a data e a hora do computador.",
                data_local(validade.not_before.timestamp())
            ));
        }
        match cert.key_usage() {
            Ok(Some(uso)) if !uso.value.digital_signature() => {
                return Some("O certificado não permite assinatura digital (uso da chave).".to_owned());
            }
            Err(_) => return Some("O certificado tem a extensão de uso da chave inválida.".to_owned()),
            _ => {}
        }
        match cert.extended_key_usage() {
            Ok(Some(uso)) if !uso.value.any && !uso.value.client_auth => Some(
                "O certificado não serve para autenticação de cliente, exigida pela SEFIN (uso estendido sem clientAuth)."
                    .to_owned(),
            ),
            Err(_) => Some("O certificado tem a extensão de uso estendido inválida.".to_owned()),
            _ => None,
        }
    }

    /// Alerta que não impede a importação.
    pub fn aviso(&self) -> Option<String> {
        let (_, cert) = X509Certificate::from_der(&self.der).ok()?;
        (!da_icp_brasil(&cert)).then(|| {
            "A certificadora não é da ICP-Brasil. A SEFIN só aceita certificados ICP-Brasil.".to_owned()
        })
    }

    /// "e-CNPJ A1 (ICP-Brasil)", "e-CPF A3 (ICP-Brasil)", "fora da ICP-Brasil"...
    pub fn tipo(&self) -> String {
        X509Certificate::from_der(&self.der)
            .map(|(_, cert)| tipo_do_certificado(&cert))
            .unwrap_or_else(|_| "certificado ilegível".to_owned())
    }

    /// Uma linha para o log: tipo, documento, chave, emissor, validade e usos. Passe o
    /// resultado por `registro::mascarar`. O nome do titular fica de fora.
    pub fn descricao(&self, agora: i64) -> String {
        let Ok((_, cert)) = X509Certificate::from_der(&self.der) else {
            return "certificado ilegível".to_owned();
        };
        let documento = documento_san(&cert)
            .ok()
            .flatten()
            .map(|d| crate::texto::format_documento(&d))
            .unwrap_or_else(|| "sem CPF/CNPJ no SAN".to_owned());
        let chave = match nome_da_chave(&cert) {
            nome if nome.starts_with("RSA") => format!("{nome} {} bits", bits_da_chave(&cert)),
            nome => nome,
        };
        let assinatura = oid_curto(&cert.signature_algorithm.algorithm);
        let emissor = cert
            .issuer()
            .iter_common_name()
            .next()
            .and_then(|a| a.as_str().ok())
            .unwrap_or("sem CN");
        let validade = cert.validity();
        let mut partes = vec![
            tipo_do_certificado(&cert),
            documento,
            format!("chave {chave}"),
            format!("assinado com {assinatura}"),
            format!("emissor {emissor}"),
            format!(
                "validade {} a {}",
                data_local(validade.not_before.timestamp()),
                data_local(validade.not_after.timestamp())
            ),
        ];
        match cert.key_usage() {
            Ok(Some(uso)) => partes.push(format!("uso {}", usos_da_chave(uso.value))),
            Ok(None) => partes.push("sem uso da chave".to_owned()),
            Err(_) => partes.push("uso da chave inválido".to_owned()),
        }
        match cert.extended_key_usage() {
            Ok(Some(uso)) => partes.push(format!("uso estendido {}", usos_estendidos(uso.value))),
            Ok(None) => partes.push("sem uso estendido".to_owned()),
            Err(_) => partes.push("uso estendido inválido".to_owned()),
        }
        partes.push(format!("SHA-256 {}", &self.sha256()[..16]));
        partes.push(match self.impedimento(agora) {
            Some(motivo) => format!("inapta: {motivo}"),
            None => "apta".to_owned(),
        });
        partes.join(" · ")
    }
}

fn bits_da_chave(cert: &X509Certificate<'_>) -> usize {
    cert.public_key().parsed().map(|p| p.key_size()).unwrap_or(0)
}

fn data_local(segundos: i64) -> String {
    chrono::DateTime::from_timestamp(segundos, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y").to_string())
        .unwrap_or_else(|| "data inválida".to_owned())
}

fn oid_curto(oid: &x509_parser::oid_registry::Oid<'_>) -> String {
    x509_parser::objects::oid2sn(oid, x509_parser::objects::oid_registry())
        .map(str::to_owned)
        .unwrap_or_else(|_| oid.to_id_string())
}

fn da_icp_brasil(cert: &X509Certificate<'_>) -> bool {
    cert.issuer()
        .iter_organization()
        .any(|o| o.as_str().is_ok_and(|o| o.trim().eq_ignore_ascii_case("ICP-Brasil")))
}

/// Pelo SAN (e-CNPJ ou e-CPF) e pela política da ICP-Brasil (2.16.76.1.2.<tipo>.<n>).
fn tipo_do_certificado(cert: &X509Certificate<'_>) -> String {
    let mut pessoa = "";
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for nome in &san.value.general_names {
            if let x509_parser::extensions::GeneralName::OtherName(oid, _) = nome {
                match oid.to_id_string().as_str() {
                    "2.16.76.1.3.2" | "2.16.76.1.3.3" | "2.16.76.1.3.4" => pessoa = "e-CNPJ",
                    "2.16.76.1.3.1" if pessoa.is_empty() => pessoa = "e-CPF",
                    _ => {}
                }
            }
        }
    }
    let mut politica = None;
    for extensao in cert.extensions() {
        if let ParsedExtension::CertificatePolicies(politicas) = extensao.parsed_extension() {
            for p in politicas {
                let id = p.policy_id.to_id_string();
                let tipo = id
                    .strip_prefix("2.16.76.1.2.")
                    .and_then(|resto| resto.split('.').next())
                    .and_then(|n| n.parse::<u32>().ok());
                politica = match tipo {
                    Some(n @ 1..=4) => Some(format!("A{n}")),
                    Some(n @ 101..=104) => Some(format!("S{}", n - 100)),
                    Some(n @ 301..=304) => Some(format!("T{}", n - 300)),
                    _ => politica,
                };
            }
        }
    }
    let base = match (pessoa, politica) {
        ("", None) => "certificado".to_owned(),
        ("", Some(p)) => format!("certificado {p}"),
        (pessoa, None) => pessoa.to_owned(),
        (pessoa, Some(p)) => format!("{pessoa} {p}"),
    };
    if da_icp_brasil(cert) {
        format!("{base} (ICP-Brasil)")
    } else {
        format!("{base} fora da ICP-Brasil")
    }
}

fn usos_da_chave(uso: &KeyUsage) -> String {
    let nomes = [
        (uso.digital_signature(), "digitalSignature"),
        (uso.non_repudiation(), "nonRepudiation"),
        (uso.key_encipherment(), "keyEncipherment"),
        (uso.data_encipherment(), "dataEncipherment"),
        (uso.key_agreement(), "keyAgreement"),
        (uso.key_cert_sign(), "keyCertSign"),
        (uso.crl_sign(), "cRLSign"),
    ];
    let lista: Vec<_> = nomes.iter().filter(|(sim, _)| *sim).map(|(_, n)| *n).collect();
    if lista.is_empty() { "nenhum".to_owned() } else { lista.join(", ") }
}

fn usos_estendidos(uso: &ExtendedKeyUsage<'_>) -> String {
    let mut lista: Vec<String> = [
        (uso.any, "any"),
        (uso.server_auth, "serverAuth"),
        (uso.client_auth, "clientAuth"),
        (uso.code_signing, "codeSigning"),
        (uso.email_protection, "emailProtection"),
        (uso.time_stamping, "timeStamping"),
        (uso.ocsp_signing, "OCSPSigning"),
    ]
    .iter()
    .filter(|(sim, _)| *sim)
    .map(|(_, n)| (*n).to_owned())
    .collect();
    lista.extend(uso.other.iter().map(oid_curto));
    if lista.is_empty() { "nenhum".to_owned() } else { lista.join(", ") }
}

impl ArquivoA1 {
    /// O arquivo original só abre em leitores que nem toda instalação tem: o leitor nativo do
    /// Windows ou o PBMAC1, que o OpenSSL do servidor Linux (3.0) não lê. Guarda-se então a
    /// identidade reempacotada no formato padrão do OpenSSL.
    pub fn precisa_normalizar(&self, pfx: &[u8]) -> bool {
        self.leitor == Leitor::Windows || diagnostico::protecao(pfx).pbmac1
    }

    /// Uma linha por identidade, para o log (passe por `registro::mascarar`).
    pub fn descricao(&self, agora: i64) -> String {
        let itens: Vec<String> = self
            .identidades
            .iter()
            .enumerate()
            .map(|(i, identidade)| format!("[{}] {}", i + 1, identidade.descricao(agora)))
            .collect();
        format!(
            "aberto pelo {}; {} identidade(s): {}",
            self.leitor.nome(),
            self.identidades.len(),
            itens.join(" | ")
        )
    }

    pub fn material(self, indice: usize) -> Res<Material> {
        let i = self
            .identidades
            .into_iter()
            .nth(indice)
            .ok_or_else(sem_par)?;
        Ok(Material {
            chave: i.chave.ok_or_else(chave_incompativel)?,
            adicionais_der: cadeia_do_titular(&i.der, &self.certs),
            cert_der: i.der,
        })
    }
}

fn cadeia_do_titular(titular: &[u8], certs: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let Ok(mut atual) = X509::from_der(titular) else {
        return Vec::new();
    };
    let mut candidatos: Vec<_> = certs
        .iter()
        .filter(|den| den.as_slice() != titular)
        .filter_map(|der| X509::from_der(der).ok().map(|cert| (der, cert)))
        .collect();
    // Uma AC pode renovar a intermediária com a mesma chave. Prefere o certificado
    // vigente quando mais de um candidato verifica a assinatura da folha.
    candidatos.sort_by_key(|(der, _)| {
        !X509Certificate::from_der(der).is_ok_and(|(_, cert)| cert.validity().is_valid())
    });
    let mut cadeia = Vec::new();
    while let Some(indice) = candidatos.iter().position(|(_, emissor)| {
        emissor.issued(&atual) == X509VerifyResult::OK
            && emissor
                .public_key()
                .is_ok_and(|key| atual.verify(&key).unwrap_or(false))
    }) {
        let (der, emissor) = candidatos.remove(indice);
        let raiz = emissor.issued(&emissor) == X509VerifyResult::OK
            && emissor
                .public_key()
                .is_ok_and(|key| emissor.verify(&key).unwrap_or(false));
        if raiz {
            break;
        }
        cadeia.push(der.clone());
        atual = emissor;
    }
    cadeia
}

/// Dados verificados no PKCS#12. A compatibilidade se refere ao algoritmo da chave.
pub struct InspecaoPfx {
    pub titular: Titular,
    pub algoritmo: String,
    pub algoritmo_fiscal: bool,
}

fn sem_par() -> Erro {
    Erro::valor("O arquivo deve conter um certificado e a chave privada correspondente.")
}

fn chave_incompativel() -> Erro {
    Erro::valor("A assinatura da NFS-e exige um certificado com chave RSA compatível.")
}

fn identidade_do_arquivo(arquivo: Pkcs12Archive) -> Res<ArquivoA1> {
    if arquivo.keys.len() > MAX_BOLSAS || arquivo.certs.len() > MAX_BOLSAS {
        return Err(Erro::valor(
            "O arquivo contém certificados ou chaves demais.",
        ));
    }
    let chaves = arquivo
        .keys
        .iter()
        .filter_map(|bolsa| PKey::private_key_from_pkcs8(bolsa.key.as_der()).ok())
        .collect();
    let certs = arquivo
        .certs
        .iter()
        .map(|bolsa| bolsa.cert.as_der().to_vec())
        .collect();
    associar_identidades(chaves, certs)
}

fn associar_identidades(chaves: Vec<PKey<Private>>, mut certs: Vec<Vec<u8>>) -> Res<ArquivoA1> {
    certs.sort_unstable();
    certs.dedup();
    let mut identidades = Vec::new();
    for der in &certs {
        let (resto, cert) = X509Certificate::from_der(der)
            .map_err(|_| Erro::valor("O arquivo contém um certificado inválido."))?;
        if !resto.is_empty() {
            return Err(Erro::valor("O arquivo contém um certificado inválido."));
        }
        if cert.is_ca() {
            continue;
        }
        let Ok(publica) = X509::from_der(der).and_then(|cert| cert.public_key()) else {
            continue;
        };
        let Some(chave) = chaves.iter().find(|chave| chave.public_eq(&publica)) else {
            continue;
        };
        let rsa = if chave.id() == Id::RSA && publica.id() == Id::RSA {
            let pkcs8 = Zeroizing::new(
                chave
                    .private_key_to_pkcs8()
                    .map_err(|_| Erro::valor("Não foi possível preparar a chave privada RSA."))?,
            );
            Some(
                RsaPrivateKey::from_pkcs8_der(&pkcs8)
                    .map_err(|_| Erro::valor("A chave privada RSA do arquivo é inválida."))?,
            )
        } else {
            None
        };
        identidades.push(Identidade {
            der: der.clone(),
            chave: rsa,
        });
    }
    if identidades.is_empty() {
        let autoridades: Vec<&Vec<u8>> = certs
            .iter()
            .filter(|der| X509Certificate::from_der(der).is_ok_and(|(_, c)| c.is_ca()))
            .collect();
        // A chave pode corresponder a um certificado marcado como autoridade certificadora
        // (CA:TRUE), como os de teste feitos com "openssl req -x509". Ele não serve de titular.
        let chave_de_autoridade = autoridades.iter().any(|der| {
            X509::from_der(der)
                .and_then(|cert| cert.public_key())
                .is_ok_and(|publica| chaves.iter().any(|chave| chave.public_eq(&publica)))
        });
        let autoridades = autoridades.len();
        return Err(Erro::valor(match (chaves.len(), certs.len()) {
            (0, 0) => "O arquivo não contém certificado nem chave privada.".to_owned(),
            (0, _) => "O arquivo não contém a chave privada, só certificados. Exporte o certificado A1 com a chave privada.".to_owned(),
            (_, 0) => "O arquivo não contém o certificado, só a chave privada.".to_owned(),
            _ if chave_de_autoridade => "O certificado da chave privada é de autoridade certificadora (CA), não de uma empresa ou pessoa. Use o certificado A1 do titular.".to_owned(),
            (_, n) if n == autoridades => format!(
                "O arquivo só contém certificados de autoridade certificadora ({n}). Falta o certificado do titular."
            ),
            (_, n) => format!(
                "A chave privada do arquivo não corresponde a nenhum certificado de titular ({n} certificado(s), {autoridades} de autoridade certificadora)."
            ),
        }));
    }
    Ok(ArquivoA1 {
        identidades,
        certs,
        leitor: Leitor::OpenSsl,
    })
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

/// Abre um PKCS#12 e obtém o par RSA usado para a assinatura da NFS-e.
pub fn carregar_pfx(pfx: &[u8], senha: &str) -> Res<Material> {
    let arquivo = abrir_pfx(pfx, senha)?;
    let mut fiscais = arquivo
        .identidades
        .iter()
        .enumerate()
        .filter(|(_, i)| i.fiscal());
    let (indice, _) = fiscais.next().ok_or_else(chave_incompativel)?;
    if fiscais.next().is_some() {
        return Err(Erro::valor(
            "O arquivo contém mais de uma identidade RSA. Selecione o certificado no cadastro.",
        ));
    }
    arquivo.material(indice)
}

/// Lê uma identidade com chave privada correspondente e informa seu algoritmo.
pub fn inspecionar_pfx(pfx: &[u8], senha: &str) -> Res<InspecaoPfx> {
    let arquivo = abrir_pfx(pfx, senha)?;
    let mut fiscais = arquivo.identidades.iter().filter(|i| i.fiscal());
    let identidade = fiscais.next().unwrap_or(&arquivo.identidades[0]);
    if fiscais.next().is_some() || (!identidade.fiscal() && arquivo.identidades.len() > 1) {
        return Err(Erro::valor(
            "O arquivo contém mais de uma identidade. Selecione o certificado no cadastro.",
        ));
    }
    Ok(InspecaoPfx {
        titular: titular(&identidade.der)?,
        algoritmo: identidade.algoritmo()?,
        algoritmo_fiscal: identidade.fiscal(),
    })
}

pub(crate) fn abrir_pfx(pfx: &[u8], senha: &str) -> Res<ArquivoA1> {
    if pfx.len() > MAX_PFX {
        return Err(Erro::valor("O certificado excede o limite de 16 MiB."));
    }
    if senha.contains('\0') {
        return Err(Erro::valor("A senha contém um caractere nulo inválido."));
    }
    // O leitor OpenSSL percorre também bolsas SafeContents aninhadas. O leitor Rust
    // ignora essas bolsas, então pode interpretar um recipiente múltiplo como simples.
    let erro_ssl = match openssl_pfx::abrir(pfx, senha) {
        Ok(arquivo) => return Ok(arquivo),
        Err(FalhaOpenSsl::Conteudo(erro)) => return Err(erro),
        Err(FalhaOpenSsl::SenhaOuIntegridade) => return Err(senha_ou_integridade(senha)),
        Err(FalhaOpenSsl::Formato(erro)) => erro,
    };
    let erro_rust = match Pkcs12Archive::from_pkcs12(pfx, senha) {
        Ok(arquivo) => {
            crate::registro::aviso(
                "certificado",
                "PKCS#12 aberto pelo leitor Rust após recusa do OpenSSL.",
            );
            let mut arquivo = identidade_do_arquivo(arquivo)?;
            arquivo.leitor = Leitor::Rust;
            return Ok(arquivo);
        }
        Err(erro) => erro,
    };
    crate::registro::aviso(
        "certificado",
        &format!("OpenSSL não abriu o PKCS#12: {erro_ssl}"),
    );
    #[cfg(windows)]
    match windows::normalizar(pfx, senha) {
        Ok(normalizado) => {
            crate::registro::aviso(
                "certificado",
                "PKCS#12 aberto pelo leitor nativo do Windows.",
            );
            let mut arquivo = match openssl_pfx::abrir(&normalizado, senha) {
                Ok(arquivo) => arquivo,
                Err(FalhaOpenSsl::Conteudo(erro)) => return Err(erro),
                Err(FalhaOpenSsl::SenhaOuIntegridade) => return Err(senha_ou_integridade(senha)),
                Err(FalhaOpenSsl::Formato(_)) => identidade_do_arquivo(
                    Pkcs12Archive::from_pkcs12(&normalizado, senha).map_err(erro_ao_abrir_pfx)?,
                )?,
            };
            arquivo.leitor = Leitor::Windows;
            return Ok(arquivo);
        }
        Err(erro) => {
            crate::registro::aviso(
                "certificado",
                &format!("O leitor nativo do Windows recusou o PKCS#12: {erro}"),
            );
        }
    }
    if erro_ssl
        .errors()
        .iter()
        .any(|erro| erro.reason() == Some("mac verify failure"))
    {
        crate::registro::aviso(
            "certificado",
            &format!("Leitor PKCS#12 em Rust: {erro_rust:?}"),
        );
        return Err(senha_ou_integridade(senha));
    }
    if erro_ssl
        .errors()
        .iter()
        .any(|erro| erro.reason() == Some("unsupported"))
    {
        let protecao = diagnostico::protecao(pfx);
        return Err(Erro::valor(format!(
            "Este PKCS#12 usa um algoritmo de proteção incompatível ({}).",
            protecao.algoritmos
        )));
    }
    Err(erro_ao_abrir_pfx(erro_rust))
}

enum FalhaOpenSsl {
    Formato(ErrorStack),
    Conteudo(Erro),
    SenhaOuIntegridade,
}

fn senha_ou_integridade(senha: &str) -> Erro {
    Erro::valor(if senha.is_empty() {
        "Não foi possível verificar a integridade do arquivo. Informe a senha se ele for protegido."
    } else {
        "Não foi possível verificar a integridade do arquivo. Confira a senha e o PKCS#12."
    })
}

fn nome_da_chave(cert: &X509Certificate<'_>) -> String {
    let algoritmo = &cert.public_key().algorithm;
    let oid = algoritmo.algorithm.to_id_string();
    match oid.as_str() {
        "1.2.840.113549.1.1.1" => "RSA",
        "1.2.840.113549.1.1.10" => "RSA-PSS",
        "1.2.840.10045.2.1" => {
            let curva = algoritmo.parameters.as_ref().and_then(|p| p.as_oid().ok());
            if curva.is_some_and(|oid| oid.to_id_string() == "1.3.36.3.3.2.8.1.1.7") {
                "ECDSA Brainpool P-256"
            } else {
                "ECDSA"
            }
        }
        "1.3.101.110" => "X25519",
        "1.3.101.111" => "X448",
        "1.3.101.112" => "Ed25519",
        "1.3.101.113" => "Ed448",
        "2.16.840.1.101.3.4.3.17" => "ML-DSA-44",
        "2.16.840.1.101.3.4.3.18" => "ML-DSA-65",
        "2.16.840.1.101.3.4.3.19" => "ML-DSA-87",
        _ => return format!("OID {oid}"),
    }
    .to_owned()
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

/// Valores ICP-Brasil em um otherName com o valor explícito [0].
fn outros_dados(valor: &[u8]) -> Option<String> {
    use x509_parser::asn1_rs::{Any, Class, FromDer, Tag};
    let (resto, campo) = Any::from_der(valor).ok()?;
    if !resto.is_empty()
        || campo.class() != Class::ContextSpecific
        || campo.tag() != Tag(0)
        || !campo.header.constructed()
    {
        return None;
    }
    let (resto, conteudo) = Any::from_der(campo.data).ok()?;
    if !resto.is_empty() || conteudo.class() != Class::Universal || conteudo.header.constructed() {
        return None;
    }
    match conteudo.tag() {
        Tag::OctetString
        | Tag::Utf8String
        | Tag::PrintableString
        | Tag::Ia5String
        | Tag::NumericString => std::str::from_utf8(conteudo.data).ok().map(str::to_owned),
        Tag::BmpString => Some(conteudo.as_bmpstring().ok()?.string()),
        _ => None,
    }
}

fn documento_san(cert: &X509Certificate<'_>) -> Res<Option<String>> {
    use x509_parser::extensions::GeneralName;
    let san = cert
        .subject_alternative_name()
        .map_err(|_| Erro::valor("A extensão de identidade do certificado está inválida."))?;
    let Some(san) = san else { return Ok(None) };
    let mut cpf = Vec::new();
    let mut cnpj = Vec::new();
    let mut pessoa_juridica = false;
    for nome in &san.value.general_names {
        let GeneralName::OtherName(oid, valor) = nome else {
            continue;
        };
        match oid.to_id_string().as_str() {
            "2.16.76.1.3.3" => {
                if let Some(dado) = outros_dados(valor) {
                    let b = dado.as_bytes();
                    if b.len() == 14
                        && b.iter().all(u8::is_ascii_alphanumeric)
                        && b[12..].iter().all(u8::is_ascii_digit)
                    {
                        cnpj.push(dado.to_ascii_uppercase());
                    }
                }
                pessoa_juridica = true;
            }
            "2.16.76.1.3.2" | "2.16.76.1.3.4" => pessoa_juridica = true,
            "2.16.76.1.3.1" => {
                // Os oito primeiros bytes são a data de nascimento; o CPF vem a seguir.
                let doc = outros_dados(valor).and_then(|dado| {
                    let inicio = dado.get(..19)?;
                    inicio
                        .bytes()
                        .all(|b| b.is_ascii_digit())
                        .then(|| inicio[8..].to_owned())
                });
                cpf.push(doc);
            }
            _ => {}
        }
    }
    if pessoa_juridica {
        cnpj.sort_unstable();
        cnpj.dedup();
        return match cnpj.as_slice() {
            [doc] => Ok(Some(doc.clone())),
            [] => Err(Erro::valor(
                "O certificado de pessoa jurídica não informa um CNPJ válido no SAN.",
            )),
            _ => Err(Erro::valor(
                "O certificado informa mais de um CNPJ de titular no SAN.",
            )),
        };
    }
    cpf.sort_unstable();
    cpf.dedup();
    match cpf.as_slice() {
        [] => Ok(None),
        [Some(doc)] => Ok(Some(doc.clone())),
        [None] => Err(Erro::valor(
            "O certificado não informa um CPF válido no SAN.",
        )),
        _ => Err(Erro::valor(
            "O certificado informa dados conflitantes de CPF no SAN.",
        )),
    }
}

/// Dados de um certificado para mostrar e conferir.
#[derive(Debug, Clone, Default)]
pub struct Titular {
    /// O titular por extenso, no formato RFC 4514 ("CN=…,OU=…,O=…,C=BR").
    pub sujeito: String,
    /// O nome comum (CN), se houver.
    pub nome_comum: Option<String>,
    /// CPF ou CNPJ identificado pelos OIDs da ICP-Brasil no SAN.
    pub documento_san: Option<String>,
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
        documento_san: documento_san(&cert)?,
        de: cert.validity().not_before.timestamp(),
        ate: cert.validity().not_after.timestamp(),
    })
}

#[cfg(test)]
mod testes_formatos_pfx {
    use openssl::{
        asn1::Asn1Time,
        hash::MessageDigest,
        nid::Nid,
        pkcs12::Pkcs12,
        pkey::{Id, PKey, Private},
        rsa::Rsa,
        x509::{X509, X509NameBuilder},
    };

    fn pfx(
        senha: &str,
        outros_nomes: &[(&str, &str)],
        ajustar: impl FnOnce(&mut openssl::pkcs12::Pkcs12Builder),
    ) -> Vec<u8> {
        let chave = PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap();
        pfx_da_chave(&chave, senha, outros_nomes, ajustar)
    }

    fn pfx_da_chave(
        chave: &PKey<Private>,
        senha: &str,
        outros_nomes: &[(&str, &str)],
        ajustar: impl FnOnce(&mut openssl::pkcs12::Pkcs12Builder),
    ) -> Vec<u8> {
        let mut nome = X509NameBuilder::new().unwrap();
        nome.append_entry_by_text("CN", "TESTE:12345678000195")
            .unwrap();
        let nome = nome.build();
        let mut c = X509::builder().unwrap();
        c.set_version(2).unwrap();
        c.set_subject_name(&nome).unwrap();
        c.set_issuer_name(&nome).unwrap();
        c.set_pubkey(chave).unwrap();
        c.set_not_before(&Asn1Time::days_from_now(0).unwrap())
            .unwrap();
        c.set_not_after(&Asn1Time::days_from_now(30).unwrap())
            .unwrap();
        if !outros_nomes.is_empty() {
            let mut san = openssl::x509::extension::SubjectAlternativeName::new();
            for &(oid, dado) in outros_nomes {
                let oid = openssl::asn1::Asn1Object::from_str(oid).unwrap();
                let mut valor = vec![0x0c, dado.len().try_into().unwrap()];
                valor.extend_from_slice(dado.as_bytes());
                san.other_name2(oid, &valor);
            }
            let extensao = san.build(&c.x509v3_context(None, None)).unwrap();
            c.append_extension(extensao).unwrap();
        }
        let resumo = if chave.id() == Id::ED25519 {
            MessageDigest::null()
        } else {
            MessageDigest::sha256()
        };
        c.sign(chave, resumo).unwrap();
        let mut b = Pkcs12::builder();
        b.name("teste").pkey(chave).cert(&c.build());
        ajustar(&mut b);
        b.build2(senha).unwrap().to_der().unwrap()
    }

    #[test]
    fn abre_formatos_que_o_leitor_em_rust_recusa() {
        // 3DES dentro de PBES2 e iterações acima do limite do leitor em Rust: só o OpenSSL lê.
        let des3 = pfx("Teste@123", &[], |b| {
            b.key_algorithm(Nid::DES_EDE3_CBC)
                .cert_algorithm(Nid::DES_EDE3_CBC);
        });
        let iter = pfx("Teste@123", &[], |b| {
            b.key_iter(1_100_000).mac_iter(1_100_000);
        });
        for arquivo in [des3, iter] {
            assert!(p12_keystore::Pkcs12Archive::from_pkcs12(&arquivo, "Teste@123").is_err());
            assert!(super::carregar_pfx(&arquivo, "Teste@123").is_ok());
            let e = super::carregar_pfx(&arquivo, "errada")
                .err()
                .unwrap()
                .to_string();
            assert!(e.contains("Confira a senha"), "{e}");
        }
        // Formato comum continua pelo leitor em Rust; senha com espaço nas pontas é respeitada.
        let comum = pfx("Teste@123", &[], |_| {});
        assert!(super::carregar_pfx(&comum, "Teste@123").is_ok());
        assert!(super::carregar_pfx(&comum, " Teste@123").is_err());
    }
    #[test]
    fn aceita_senha_vazia_e_prefere_cnpj_do_san_ao_cn() {
        let arquivo = pfx("", &[("2.16.76.1.3.3", "AB12CD34EF5695")], |_| {});
        let material = super::carregar_pfx(&arquivo, "").unwrap();
        let titular = super::titular(&material.cert_der).unwrap();
        assert_eq!(
            crate::cadastro::doc_do_certificado(&titular),
            "AB12CD34EF5695"
        );
    }

    #[test]
    fn cpf_do_san_vem_depois_da_data_de_nascimento() {
        let arquivo = pfx(
            "Teste@123",
            &[("2.16.76.1.3.1", "010119801234567890900000000000000")],
            |_| {},
        );
        let material = super::carregar_pfx(&arquivo, "Teste@123").unwrap();
        let titular = super::titular(&material.cert_der).unwrap();
        assert_eq!(crate::cadastro::doc_do_certificado(&titular), "12345678909");
    }

    #[test]
    fn diagnostica_ed25519_sem_habilitar_assinatura_fiscal() {
        let chave = PKey::generate_ed25519().unwrap();
        let arquivo = pfx_da_chave(&chave, "Teste@123", &[], |_| {});
        let inspecao = super::inspecionar_pfx(&arquivo, "Teste@123").unwrap();
        assert_eq!(inspecao.algoritmo, "Ed25519");
        assert_eq!(
            crate::cadastro::doc_do_certificado(&inspecao.titular),
            "12345678000195"
        );
        assert!(!inspecao.algoritmo_fiscal);
        assert!(super::carregar_pfx(&arquivo, "Teste@123").is_err());
        assert!(super::inspecionar_pfx(&arquivo, "senha errada").is_err());
    }

    #[test]
    fn recusa_certificado_ed25519_de_outra_chave() {
        let primeira_chave = PKey::generate_ed25519().unwrap();
        let segunda_chave = PKey::generate_ed25519().unwrap();
        let primeiro = pfx_da_chave(&primeira_chave, "teste", &[], |_| {});
        let segundo = pfx_da_chave(&segunda_chave, "teste", &[], |_| {});
        let mut arquivo = p12_keystore::Pkcs12Archive::from_pkcs12(&primeiro, "teste").unwrap();
        arquivo.certs = p12_keystore::Pkcs12Archive::from_pkcs12(&segundo, "teste")
            .unwrap()
            .certs;
        assert!(super::identidade_do_arquivo(arquivo).is_err());
    }

    /// Certificado RSA com validade e extensões à escolha (dias relativos a hoje).
    fn pfx_com(
        bits: u32,
        de: i64,
        ate: i64,
        extensoes: impl FnOnce(&mut openssl::x509::X509Builder),
    ) -> Vec<u8> {
        let chave = PKey::from_rsa(Rsa::generate(bits).unwrap()).unwrap();
        let mut nome = X509NameBuilder::new().unwrap();
        nome.append_entry_by_text("CN", "TESTE:12345678000195").unwrap();
        nome.append_entry_by_text("O", "ICP-Brasil").unwrap();
        let nome = nome.build();
        let mut c = X509::builder().unwrap();
        c.set_version(2).unwrap();
        c.set_subject_name(&nome).unwrap();
        c.set_issuer_name(&nome).unwrap();
        c.set_pubkey(&chave).unwrap();
        let agora = chrono::Utc::now().timestamp();
        c.set_not_before(&Asn1Time::from_unix(agora + de * 86_400).unwrap()).unwrap();
        c.set_not_after(&Asn1Time::from_unix(agora + ate * 86_400).unwrap()).unwrap();
        extensoes(&mut c);
        c.sign(&chave, MessageDigest::sha256()).unwrap();
        let mut b = Pkcs12::builder();
        b.pkey(&chave).cert(&c.build());
        b.build2("teste").unwrap().to_der().unwrap()
    }

    fn impedimento(pfx: &[u8]) -> Option<String> {
        let arquivo = super::abrir_pfx(pfx, "teste").unwrap();
        arquivo.identidades[0].impedimento(chrono::Utc::now().timestamp())
    }

    #[test]
    fn recusa_certificado_inapto_para_a_nfse_com_o_motivo() {
        use openssl::x509::extension::{ExtendedKeyUsage, KeyUsage};
        let apto = pfx_com(2048, -1, 365, |c| {
            let ku = KeyUsage::new().digital_signature().non_repudiation().key_encipherment().build().unwrap();
            let eku = ExtendedKeyUsage::new().client_auth().email_protection().build().unwrap();
            c.append_extension(ku).unwrap();
            c.append_extension(eku).unwrap();
        });
        assert_eq!(impedimento(&apto), None);
        // Sem as extensões de uso também serve (nada restringe).
        assert_eq!(impedimento(&pfx_com(2048, -1, 365, |_| {})), None);
        // Relógio um pouco atrasado: tolerância de 15 minutos.
        let agora = pfx_com(2048, 0, 365, |_| {});
        assert_eq!(impedimento(&agora), None);

        let casos: [(Vec<u8>, &str); 5] = [
            (pfx_com(1024, -1, 365, |_| {}), "tem 1024 bits"),
            (pfx_com(2048, -400, -1, |_| {}), "venceu em"),
            (pfx_com(2048, 2, 365, |_| {}), "Confira a data e a hora do computador"),
            (
                pfx_com(2048, -1, 365, |c| {
                    c.append_extension(KeyUsage::new().key_encipherment().build().unwrap()).unwrap();
                }),
                "não permite assinatura digital",
            ),
            (
                pfx_com(2048, -1, 365, |c| {
                    c.append_extension(ExtendedKeyUsage::new().server_auth().build().unwrap()).unwrap();
                }),
                "sem clientAuth",
            ),
        ];
        for (arquivo, esperado) in casos {
            let motivo = impedimento(&arquivo).unwrap_or_default();
            assert!(motivo.contains(esperado), "{motivo:?} sem {esperado:?}");
            // A leitura para assinar não muda: um certificado já guardado continua abrindo.
            assert!(super::carregar_pfx(&arquivo, "teste").is_ok());
        }
        // Certificado de autoridade certificadora com a própria chave: recusado com o motivo.
        let ca = pfx_com(2048, -1, 365, |c| {
            use openssl::x509::extension::BasicConstraints;
            c.append_extension(BasicConstraints::new().critical().ca().build().unwrap()).unwrap();
        });
        let erro = super::abrir_pfx(&ca, "teste").err().map(|e| e.msg).unwrap_or_default();
        assert!(erro.contains("autoridade certificadora (CA)"), "{erro}");
        let ed = pfx_da_chave(&PKey::generate_ed25519().unwrap(), "teste", &[], |_| {});
        let motivo = impedimento(&ed).unwrap();
        assert!(motivo.contains("Ed25519") && motivo.contains("chave RSA"), "{motivo}");
    }

    #[test]
    fn descreve_a_identidade_para_o_log_sem_o_titular() {
        let arquivo = pfx("teste", &[("2.16.76.1.3.3", "12345678000195")], |_| {});
        let aberto = super::abrir_pfx(&arquivo, "teste").unwrap();
        assert_eq!(aberto.leitor, super::Leitor::OpenSsl);
        assert!(!aberto.precisa_normalizar(&arquivo));
        let linha = crate::registro::mascarar(&aberto.descricao(chrono::Utc::now().timestamp()));
        assert!(linha.contains("aberto pelo OpenSSL; 1 identidade(s)"), "{linha}");
        assert!(linha.contains("e-CNPJ fora da ICP-Brasil"), "{linha}");
        assert!(linha.contains("12.***.***/0001-**"), "{linha}");
        assert!(linha.contains("chave RSA 2048 bits"), "{linha}");
        assert!(linha.contains("assinado com sha256WithRSAEncryption"), "{linha}");
        assert!(linha.contains("· apta"), "{linha}");
        // Autoassinado: o emissor é o próprio titular, e o documento sai mascarado também ali.
        assert!(!linha.contains("12345678000195"), "{linha}");
        assert!(aberto.identidades[0].aviso().unwrap().contains("ICP-Brasil"));
    }

    #[test]
    fn associa_multiplas_identidades_sem_confiar_nos_atributos_das_bolsas() {
        let a = pfx("teste", &[("2.16.76.1.3.3", "12345678000195")], |_| {});
        let b = pfx(
            "teste",
            &[("2.16.76.1.3.1", "010119801234567890900000000000000")],
            |_| {},
        );
        let mut ambos = p12_keystore::Pkcs12Archive::from_pkcs12(&a, "teste").unwrap();
        let mut outro = p12_keystore::Pkcs12Archive::from_pkcs12(&b, "teste").unwrap();
        ambos.keys.append(&mut outro.keys);
        ambos.certs.append(&mut outro.certs);
        for bolsa in &mut ambos.keys {
            bolsa.local_key_id = None;
        }
        ambos.certs.reverse();
        ambos.certs.push(ambos.certs[0].clone());
        let arquivo = super::identidade_do_arquivo(ambos).unwrap();
        assert_eq!(arquivo.identidades.len(), 2);
        let indice = arquivo
            .identidades
            .iter()
            .position(|i| {
                super::titular(&i.der).unwrap().documento_san.as_deref() == Some("12345678909")
            })
            .unwrap();
        let original = arquivo.identidades[indice].sha256();
        let escolhido = arquivo.material(indice).unwrap();
        let empacotado = escolhido.empacotar(" senha sintética ").unwrap();
        let reaberto = super::carregar_pfx(&empacotado, " senha sintética ").unwrap();
        assert_eq!(reaberto.sha256(), original);
        assert!(reaberto.adicionais_der.is_empty());
    }
}
