//! Enumeração de bolsas PKCS#12 que o leitor portátil não decodifica.
use std::ffi::{c_char, c_int, c_void};
use std::ptr::{self, NonNull};

use foreign_types::ForeignType;
use openssl::{
    error::ErrorStack,
    lib_ctx::LibCtx,
    pkcs12::Pkcs12,
    pkey::{PKey, Private},
    provider::Provider,
    x509::X509,
};
use openssl_sys as ffi;
use rsa::pkcs8::der::zeroize::Zeroizing;
use x509_parser::asn1_rs::{Any, FromDer};

use super::{ArquivoA1, FalhaOpenSsl, MAX_BOLSAS, associar_identidades};
use crate::erro::Erro;

enum Bolsa {}
enum ChaveCifrada {}

unsafe extern "C" {
    fn PKCS12_mac_present(pfx: *const ffi::PKCS12) -> c_int;
    fn PKCS12_get0_mac(
        mac: *mut *const ffi::ASN1_OCTET_STRING,
        alg: *mut *const ffi::X509_ALGOR,
        sal: *mut *const ffi::ASN1_OCTET_STRING,
        iter: *mut *const ffi::ASN1_INTEGER,
        pfx: *const ffi::PKCS12,
    );
    fn ASN1_INTEGER_get_uint64(out: *mut u64, valor: *const ffi::ASN1_INTEGER) -> c_int;
    fn PKCS12_verify_mac(pfx: *mut ffi::PKCS12, senha: *const c_char, n: c_int) -> c_int;
    fn PKCS12_unpack_authsafes(pfx: *const ffi::PKCS12) -> *mut ffi::OPENSSL_STACK;
    fn PKCS12_unpack_p7data(p7: *mut ffi::PKCS7) -> *mut ffi::OPENSSL_STACK;
    fn PKCS12_unpack_p7encdata(
        p7: *mut ffi::PKCS7,
        senha: *const c_char,
        n: c_int,
    ) -> *mut ffi::OPENSSL_STACK;
    fn PKCS12_SAFEBAG_free(bolsa: *mut Bolsa);
    fn PKCS12_SAFEBAG_get_nid(bolsa: *const Bolsa) -> c_int;
    fn PKCS12_SAFEBAG_get_bag_nid(bolsa: *const Bolsa) -> c_int;
    fn PKCS12_SAFEBAG_get1_cert(bolsa: *const Bolsa) -> *mut ffi::X509;
    fn PKCS12_SAFEBAG_get0_p8inf(bolsa: *const Bolsa) -> *const ffi::PKCS8_PRIV_KEY_INFO;
    fn PKCS12_SAFEBAG_get0_pkcs8(bolsa: *const Bolsa) -> *const ChaveCifrada;
    fn X509_SIG_get0(
        valor: *const ChaveCifrada,
        alg: *mut *const ffi::X509_ALGOR,
        dados: *mut *const ffi::ASN1_OCTET_STRING,
    );
    fn PKCS12_SAFEBAG_get0_safes(bolsa: *const Bolsa) -> *const ffi::OPENSSL_STACK;
    fn PKCS12_decrypt_skey(
        bolsa: *const Bolsa,
        senha: *const c_char,
        n: c_int,
    ) -> *mut ffi::PKCS8_PRIV_KEY_INFO;
    fn OSSL_LIB_CTX_set0_default(ctx: *mut ffi::OSSL_LIB_CTX) -> *mut ffi::OSSL_LIB_CTX;
}

struct Pilha {
    dados: NonNull<ffi::OPENSSL_STACK>,
    liberar: unsafe extern "C" fn(*mut c_void),
}

impl Pilha {
    fn nova(
        dados: *mut ffi::OPENSSL_STACK,
        liberar: unsafe extern "C" fn(*mut c_void),
    ) -> Result<Self, FalhaOpenSsl> {
        Ok(Self {
            dados: NonNull::new(dados).ok_or_else(erro_ssl)?,
            liberar,
        })
    }
}

impl Drop for Pilha {
    fn drop(&mut self) {
        // SAFETY: a pilha é própria e cada elemento foi criado pela função unpack.
        unsafe { ffi::OPENSSL_sk_pop_free(self.dados.as_ptr(), Some(self.liberar)) };
    }
}

unsafe extern "C" fn liberar_p7(p: *mut c_void) {
    // SAFETY: o callback pertence exclusivamente à pilha de PKCS7.
    unsafe { ffi::PKCS7_free(p.cast()) };
}

unsafe extern "C" fn liberar_bolsa(p: *mut c_void) {
    // SAFETY: o callback pertence exclusivamente à pilha de bolsas.
    unsafe { PKCS12_SAFEBAG_free(p.cast()) };
}

struct ContextoPadraoAnterior(*mut ffi::OSSL_LIB_CTX);

impl Drop for ContextoPadraoAnterior {
    fn drop(&mut self) {
        // SAFETY: restaura o contexto anterior desta mesma thread antes de liberar o novo.
        unsafe { OSSL_LIB_CTX_set0_default(self.0) };
    }
}

fn erro_ssl() -> FalhaOpenSsl {
    FalhaOpenSsl::Formato(ErrorStack::get())
}

fn conteudo(msg: &'static str) -> FalhaOpenSsl {
    FalhaOpenSsl::Conteudo(Erro::valor(msg))
}

struct MaterialBruto {
    chaves: Vec<PKey<Private>>,
    certs: Vec<Vec<u8>>,
    bolsas: usize,
    custo: u64,
}

fn parametros_invalidos() -> FalhaOpenSsl {
    conteudo("O arquivo contém parâmetros de proteção PKCS#12 inválidos.")
}

fn debitar(custo: &mut u64, iter: u64) -> Result<(), FalhaOpenSsl> {
    // A soma também limita arquivos com muitas bolsas abaixo do limite por derivação.
    if iter == 0 || iter > 2_000_000 || *custo > 8_000_000 - iter {
        return Err(conteudo(
            "O esforço de derivação do PKCS#12 excede o limite de importação.",
        ));
    }
    *custo += iter;
    Ok(())
}

unsafe fn limitar_algoritmo(
    alg: *const ffi::X509_ALGOR,
    custo: &mut u64,
) -> Result<(), FalhaOpenSsl> {
    if alg.is_null() {
        return Err(parametros_invalidos());
    }
    let mut oid = ptr::null();
    let mut tipo = 0;
    let mut valor = ptr::null();
    // SAFETY: alg é emprestado da estrutura OpenSSL em leitura. Os três retornos são get0.
    unsafe { ffi::X509_ALGOR_get0(&mut oid, &mut tipo, &mut valor, alg) };
    let mut buffer = [0; 96];
    let n = unsafe { ffi::OBJ_obj2txt(buffer.as_mut_ptr(), buffer.len() as c_int, oid, 1) };
    if n <= 0 || n as usize >= buffer.len() {
        return Err(parametros_invalidos());
    }
    let oid = unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) }.to_bytes();
    let pbes2 = oid == b"1.2.840.113549.1.5.13";
    let pbmac1 = oid == b"1.2.840.113549.1.5.14";
    let legado =
        oid.starts_with(b"1.2.840.113549.1.12.1.") || oid.starts_with(b"1.2.840.113549.1.5.");
    if !pbes2 && !pbmac1 && !legado {
        // Nos MAC tradicionais o contador está no MacData, não no AlgorithmIdentifier.
        return Ok(());
    }
    if tipo != ffi::V_ASN1_SEQUENCE || valor.is_null() {
        return Err(parametros_invalidos());
    }
    let valor = valor.cast::<ffi::ASN1_STRING>();
    let n = unsafe { ffi::ASN1_STRING_length(valor) };
    let dados = unsafe { ffi::ASN1_STRING_get0_data(valor) };
    if n <= 0 || dados.is_null() {
        return Err(parametros_invalidos());
    }
    // SAFETY: a sequência ASN.1 foi criada pelo OpenSSL e é válida durante esta chamada.
    let dados = unsafe { std::slice::from_raw_parts(dados, n as usize) };
    let (_, parametros) = Any::from_der(dados).map_err(|_| parametros_invalidos())?;
    let parametros = if pbes2 || pbmac1 {
        let (_, kdf) = Any::from_der(parametros.data).map_err(|_| parametros_invalidos())?;
        let (resto, tipo) = Any::from_der(kdf.data).map_err(|_| parametros_invalidos())?;
        let tipo = tipo.as_oid().map_err(|_| parametros_invalidos())?;
        if tipo.to_id_string() != "1.2.840.113549.1.5.12" {
            return Err(conteudo(
                "O algoritmo de derivação usado pelo PKCS#12 não é compatível.",
            ));
        }
        Any::from_der(resto).map_err(|_| parametros_invalidos())?.1
    } else {
        parametros
    };
    let (resto, _) = Any::from_der(parametros.data).map_err(|_| parametros_invalidos())?;
    let (_, iter) = Any::from_der(resto).map_err(|_| parametros_invalidos())?;
    let iter = iter.as_u64().map_err(|_| parametros_invalidos())?;
    debitar(custo, iter)
}

#[derive(Clone, Copy)]
struct Senha {
    valor: *const c_char,
    len: c_int,
}

/// A configuração do provedor legado vale só durante esta abertura e nesta thread.
pub(super) fn abrir(pfx: &[u8], senha: &str) -> Result<ArquivoA1, FalhaOpenSsl> {
    let contexto = LibCtx::new().map_err(FalhaOpenSsl::Formato)?;
    let _padrao = Provider::load(Some(&contexto), "default").map_err(FalhaOpenSsl::Formato)?;
    let _legado = Provider::load(Some(&contexto), "legacy").ok();
    // SAFETY: contexto e provedores permanecem vivos até a restauração do padrão da thread.
    let _anterior = ContextoPadraoAnterior(unsafe { OSSL_LIB_CTX_set0_default(contexto.as_ptr()) });
    let mut cursor = pfx.as_ptr();
    // SAFETY: o cursor aponta para pfx, limitado antes desta chamada. d2i só avança
    // o cursor e entrega a posse do objeto devolvido, quando a decodificação funciona.
    let aberto = unsafe {
        let p = ffi::d2i_PKCS12(ptr::null_mut(), &mut cursor, pfx.len() as _);
        let p = NonNull::new(p).ok_or_else(erro_ssl)?;
        Pkcs12::from_ptr(p.as_ptr())
    };
    if cursor != pfx.as_ptr().wrapping_add(pfx.len()) {
        return Err(conteudo("O arquivo contém dados extras após o PKCS#12."));
    }
    let mut bytes = Zeroizing::new(senha.as_bytes().to_vec());
    bytes.push(0);
    let fornecida = Senha {
        valor: bytes.as_ptr().cast(),
        len: senha
            .len()
            .try_into()
            .map_err(|_| conteudo("A senha é grande demais."))?,
    };
    // SAFETY: o PKCS#12 pertence a aberto e o buffer de senha permanece vivo durante a leitura.
    let bruto = unsafe { ler(&aberto, fornecida, senha.is_empty())? };
    associar_identidades(bruto.chaves, bruto.certs).map_err(FalhaOpenSsl::Conteudo)
}

unsafe fn ler(pfx: &Pkcs12, senha: Senha, vazia: bool) -> Result<MaterialBruto, FalhaOpenSsl> {
    let pfx = pfx.as_ptr();
    let nula = Senha {
        valor: ptr::null(),
        len: 0,
    };
    let mut custo = 0;
    // SAFETY: pfx e senha são emprestados por abrir.
    let senha = unsafe {
        let tem_mac = PKCS12_mac_present(pfx) != 0;
        if tem_mac {
            let mut algoritmo = ptr::null();
            let mut iter = ptr::null();
            PKCS12_get0_mac(
                ptr::null_mut(),
                &mut algoritmo,
                ptr::null_mut(),
                &mut iter,
                pfx,
            );
            let mut n = 1;
            if !iter.is_null() && ASN1_INTEGER_get_uint64(&mut n, iter) != 1 {
                return Err(parametros_invalidos());
            }
            // O PFX com senha vazia pode exigir até duas verificações de MAC.
            debitar(&mut custo, n)?;
            limitar_algoritmo(algoritmo, &mut custo)?;
        }
        if !tem_mac {
            senha
        } else if vazia && PKCS12_verify_mac(pfx, nula.valor, 0) == 1 {
            nula
        } else if PKCS12_verify_mac(pfx, senha.valor, senha.len) == 1 {
            senha
        } else {
            let erro = ErrorStack::get();
            if erro.errors().is_empty() {
                return Err(FalhaOpenSsl::SenhaOuIntegridade);
            }
            return Err(FalhaOpenSsl::Formato(erro));
        }
    };
    // SAFETY: as pilhas devolvidas por unpack são próprias e liberadas com o tipo correto.
    let pilha = Pilha::nova(unsafe { PKCS12_unpack_authsafes(pfx) }, liberar_p7)?;
    let mut bruto = MaterialBruto {
        chaves: Vec::new(),
        certs: Vec::new(),
        bolsas: 0,
        custo,
    };
    let quantidade = unsafe { ffi::OPENSSL_sk_num(pilha.dados.as_ptr()) };
    if quantidade as usize > MAX_BOLSAS {
        return Err(conteudo("O arquivo contém elementos demais."));
    }
    for i in 0..quantidade {
        // SAFETY: i pertence à pilha de PKCS7. O tipo da união é determinado pelo OID.
        let bolsas = unsafe {
            let p7 = ffi::OPENSSL_sk_value(pilha.dados.as_ptr(), i).cast::<ffi::PKCS7>();
            let p7 = NonNull::new(p7).ok_or_else(erro_ssl)?.as_ptr();
            match ffi::OBJ_obj2nid((*p7).type_) {
                ffi::NID_pkcs7_data => PKCS12_unpack_p7data(p7),
                ffi::NID_pkcs7_encrypted => {
                    let dados = (*p7)
                        .d
                        .encrypted
                        .as_ref()
                        .and_then(|e| e.enc_data.as_ref())
                        .ok_or_else(parametros_invalidos)?;
                    limitar_algoritmo(dados.algorithm, &mut bruto.custo)?;
                    PKCS12_unpack_p7encdata(p7, senha.valor, senha.len)
                }
                _ => {
                    return Err(conteudo(
                        "O arquivo usa uma estrutura PKCS#12 não reconhecida.",
                    ));
                }
            }
        };
        let bolsas = Pilha::nova(bolsas, liberar_bolsa)?;
        // SAFETY: a pilha de bolsas e a senha vivem durante a visita.
        unsafe { coletar(bolsas.dados.as_ptr(), senha, &mut bruto, 0)? };
    }
    Ok(bruto)
}

unsafe fn coletar(
    pilha: *const ffi::OPENSSL_STACK,
    senha: Senha,
    bruto: &mut MaterialBruto,
    profundidade: usize,
) -> Result<(), FalhaOpenSsl> {
    if pilha.is_null() || profundidade > 8 {
        return Err(conteudo("O arquivo contém uma estrutura PKCS#12 inválida."));
    }
    // SAFETY: a pilha de bolsas pertence ao PKCS#12 em leitura, com elementos vivos.
    let quantidade = unsafe { ffi::OPENSSL_sk_num(pilha) };
    bruto.bolsas += quantidade as usize;
    if bruto.bolsas > MAX_BOLSAS {
        return Err(conteudo("O arquivo contém elementos demais."));
    }
    for i in 0..quantidade {
        // SAFETY: o índice está dentro da pilha. get0 devolve empréstimo e get1 transfere posse.
        unsafe {
            let bolsa = ffi::OPENSSL_sk_value(pilha, i).cast::<Bolsa>();
            let bolsa = NonNull::new(bolsa).ok_or_else(erro_ssl)?.as_ptr();
            let nid = PKCS12_SAFEBAG_get_nid(bolsa);
            if nid == ffi::NID_safeContentsBag {
                coletar(
                    PKCS12_SAFEBAG_get0_safes(bolsa),
                    senha,
                    bruto,
                    profundidade + 1,
                )?;
            } else if nid == ffi::NID_certBag
                && PKCS12_SAFEBAG_get_bag_nid(bolsa) == ffi::NID_x509Certificate
            {
                let cert = NonNull::new(PKCS12_SAFEBAG_get1_cert(bolsa)).ok_or_else(erro_ssl)?;
                bruto.certs.push(
                    X509::from_ptr(cert.as_ptr())
                        .to_der()
                        .map_err(FalhaOpenSsl::Formato)?,
                );
            } else if nid == ffi::NID_keyBag || nid == ffi::NID_pkcs8ShroudedKeyBag {
                let chave = if nid == ffi::NID_keyBag {
                    let info = PKCS12_SAFEBAG_get0_p8inf(bolsa);
                    if info.is_null() {
                        return Err(erro_ssl());
                    }
                    ffi::EVP_PKCS82PKEY(info)
                } else {
                    let cifrada = NonNull::new(PKCS12_SAFEBAG_get0_pkcs8(bolsa).cast_mut())
                        .ok_or_else(parametros_invalidos)?;
                    let mut algoritmo = ptr::null();
                    X509_SIG_get0(cifrada.as_ptr(), &mut algoritmo, ptr::null_mut());
                    limitar_algoritmo(algoritmo, &mut bruto.custo)?;
                    let info = NonNull::new(PKCS12_decrypt_skey(bolsa, senha.valor, senha.len))
                        .ok_or_else(erro_ssl)?;
                    let chave = ffi::EVP_PKCS82PKEY(info.as_ptr());
                    ffi::PKCS8_PRIV_KEY_INFO_free(info.as_ptr());
                    chave
                };
                if let Some(chave) = NonNull::new(chave) {
                    bruto.chaves.push(PKey::from_ptr(chave.as_ptr()));
                } else {
                    // Uma chave privada que o OpenSSL não reconhece não impede o uso das demais.
                    let _ = ErrorStack::get();
                }
            }
        }
    }
    Ok(())
}
