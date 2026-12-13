use std::{
    error::Error,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use openssl::{
    asn1::{Asn1Integer, Asn1Time},
    bn::{BigNum, MsbOption},
    ec::{EcGroup, EcKey},
    hash::MessageDigest,
    nid::Nid,
    pkey::PKey,
    sha::sha256,
    ssl::{SslAcceptor, SslMethod},
    x509::{X509, X509NameBuilder},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

#[derive(Deserialize, Serialize)]
struct Segredos {
    certificado: Vec<u8>,
    chave: Vec<u8>,
    codigo: String,
}

/// Certificado TLS e código de acesso do servidor. O código não leva o endereço do servidor:
/// cada computador cliente usa a rota que tem até ele (rede local, VPN, internet).
pub(super) struct Acesso {
    arquivo: PathBuf,
    _guarda: File,
    porta: u16,
    segredos: Segredos,
    codigo: watch::Sender<[u8; 32]>,
    codigo_recente: bool,
}

impl Acesso {
    pub(super) fn abrir(arquivo: PathBuf, porta: u16) -> Result<Self, Box<dyn Error>> {
        if let Some(pasta) = arquivo.parent() {
            fs::create_dir_all(pasta)?;
        }
        let guarda = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(arquivo.with_extension("lock"))?;
        guarda
            .try_lock()
            .map_err(|_| io::Error::other("Já existe um servidor usando este código de acesso."))?;
        let (segredos, codigo_recente) = match fs::read(&arquivo) {
            Ok(dados) => (serde_json::from_slice::<Segredos>(&dados)?, false),
            Err(erro) if erro.kind() == io::ErrorKind::NotFound => {
                let segredos = Segredos::gerar()?;
                gravar(&arquivo, &segredos)?;
                (segredos, true)
            }
            Err(erro) => return Err(erro.into()),
        };
        let (codigo, _) = watch::channel(sha256(segredos.codigo.as_bytes()));
        Ok(Self {
            arquivo,
            _guarda: guarda,
            porta,
            segredos,
            codigo,
            codigo_recente,
        })
    }

    pub(super) fn tls(&self) -> Result<SslAcceptor, openssl::error::ErrorStack> {
        let certificado = X509::from_der(&self.segredos.certificado)?;
        let chave = PKey::private_key_from_der(&self.segredos.chave)?;
        let mut tls = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server())?;
        tls.set_certificate(&certificado)?;
        tls.set_private_key(&chave)?;
        tls.check_private_key()?;
        Ok(tls.build())
    }

    /// TLS do painel web: o certificado do domínio, se houver `painel-web\certificado.pem` e
    /// `painel-web\chave.pem` na pasta de dados; senão, o mesmo certificado do servidor (o
    /// navegador avisa que não o conhece).
    pub(super) fn tls_web(&self, dados: &Path) -> Result<SslAcceptor, Box<dyn Error>> {
        let pasta = dados.join("painel-web");
        let (certificado, chave) = (pasta.join("certificado.pem"), pasta.join("chave.pem"));
        if !certificado.is_file() || !chave.is_file() {
            return Ok(self.tls()?);
        }
        let mut tls = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls_server())?;
        tls.set_certificate_chain_file(&certificado).map_err(|_| {
            io::Error::other("O certificado HTTPS da aba WEB (painel-web/certificado.pem) é inválido.")
        })?;
        tls.set_private_key_file(&chave, openssl::ssl::SslFiletype::PEM).map_err(|_| {
            io::Error::other("A chave do certificado HTTPS da aba WEB (painel-web/chave.pem) é inválida.")
        })?;
        tls.check_private_key()?;
        Ok(tls.build())
    }

    /// O que a ponte do Baiacu Web usa para entrar na porta dos computadores deste servidor: o
    /// código de acesso em vigor e o sha256 do certificado (conferido do outro lado da conexão).
    pub(super) fn credencial_local(&self) -> (String, [u8; 32]) {
        (self.segredos.codigo.clone(), sha256(&self.segredos.certificado))
    }

    pub(super) fn observar(&self) -> watch::Receiver<[u8; 32]> {
        self.codigo.subscribe()
    }

    pub(super) fn convite(&mut self) -> Value {
        let dados = json!({
            "porta": self.porta,
            "chave": self.segredos.codigo,
            "certificado": hex::encode(sha256(&self.segredos.certificado)),
        });
        let codigo = URL_SAFE_NO_PAD.encode(dados.to_string());
        let novo = std::mem::take(&mut self.codigo_recente);
        json!({"tipo": "codigo", "codigo": format!("BAIACU1.{codigo}"), "novo": novo})
    }

    pub(super) fn girar_codigo(&mut self) -> Result<Value, Box<dyn Error>> {
        let novo = gerar_codigo()?;
        let anterior = std::mem::replace(&mut self.segredos.codigo, novo);
        if let Err(erro) = gravar(&self.arquivo, &self.segredos) {
            self.segredos.codigo = anterior;
            return Err(erro);
        }
        self.codigo
            .send_replace(sha256(self.segredos.codigo.as_bytes()));
        self.codigo_recente = true;
        Ok(self.convite())
    }
}

impl Segredos {
    fn gerar() -> Result<Self, Box<dyn Error>> {
        let grupo = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1)?;
        let chave = PKey::from_ec_key(EcKey::generate(&grupo)?)?;
        let mut nome = X509NameBuilder::new()?;
        nome.append_entry_by_nid(Nid::COMMONNAME, "Baiacu NFS-e Server")?;
        let nome = nome.build();
        let mut serial = BigNum::new()?;
        serial.rand(128, MsbOption::ONE, false)?;
        let serial = Asn1Integer::from_bn(&serial)?;
        let inicio = Asn1Time::days_from_now(0)?;
        let fim = Asn1Time::days_from_now(3650)?;
        let mut certificado = X509::builder()?;
        certificado.set_version(2)?;
        certificado.set_serial_number(&serial)?;
        certificado.set_subject_name(&nome)?;
        certificado.set_issuer_name(&nome)?;
        certificado.set_pubkey(&chave)?;
        certificado.set_not_before(&inicio)?;
        certificado.set_not_after(&fim)?;
        certificado.sign(&chave, MessageDigest::sha256())?;
        Ok(Self {
            certificado: certificado.build().to_der()?,
            chave: chave.private_key_to_der()?,
            codigo: gerar_codigo()?,
        })
    }
}

fn gerar_codigo() -> Result<String, openssl::error::ErrorStack> {
    let mut bytes = [0u8; 32];
    openssl::rand::rand_bytes(&mut bytes)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn gravar(arquivo: &Path, segredos: &Segredos) -> Result<(), Box<dyn Error>> {
    let temporario = arquivo.with_extension("tmp");
    let mut destino = File::create(&temporario)?;
    serde_json::to_writer(&mut destino, segredos)?;
    destino.flush()?;
    destino.sync_all()?;
    drop(destino);
    fs::rename(temporario, arquivo)?;
    Ok(())
}
