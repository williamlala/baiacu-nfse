//! Leitor nativo de PKCS#12, usado quando os leitores portáveis não abrem o arquivo.
use rsa::pkcs8::der::zeroize::Zeroizing;
use std::{io, ptr};
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_EXPORTABLE, CRYPT_INTEGER_BLOB, CertCloseStore, EXPORT_PRIVATE_KEYS, HCERTSTORE,
    PFXExportCertStoreEx, PFXImportCertStore, PKCS12_ALWAYS_CNG_KSP, PKCS12_NO_PERSIST_KEY,
    REPORT_NOT_ABLE_TO_EXPORT_PRIVATE_KEY,
};

struct CofreTemporario(HCERTSTORE);

impl Drop for CofreTemporario {
    fn drop(&mut self) {
        // SAFETY: o identificador pertence a este objeto e foi criado por PFXImportCertStore.
        unsafe { CertCloseStore(self.0, 0) };
    }
}

/// Abre o arquivo com o Windows e reexporta em memória no formato que o leitor Rust entende.
pub(super) fn normalizar(pfx: &[u8], senha: &str) -> io::Result<Zeroizing<Vec<u8>>> {
    let senha = Zeroizing::new(
        senha
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>(),
    );
    let entrada = CRYPT_INTEGER_BLOB {
        cbData: pfx.len().try_into().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "certificado grande demais")
        })?,
        pbData: pfx.as_ptr().cast_mut(),
    };
    // SAFETY: a entrada e a senha terminada em zero permanecem vivas durante a chamada.
    // A API abre um repositório temporário e mantém as chaves apenas em memória.
    let handle = unsafe {
        PFXImportCertStore(
            &entrada,
            senha.as_ptr(),
            CRYPT_EXPORTABLE | PKCS12_ALWAYS_CNG_KSP | PKCS12_NO_PERSIST_KEY,
        )
    };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let cofre = CofreTemporario(handle);

    let exportar = |saida: &mut CRYPT_INTEGER_BLOB| {
        // SAFETY: o repositório está aberto. A saída aponta para o buffer indicado pelo tamanho,
        // ou para nulo na primeira chamada, quando a API só informa o tamanho necessário.
        let ok = unsafe {
            PFXExportCertStoreEx(
                cofre.0,
                saida,
                senha.as_ptr(),
                ptr::null(),
                EXPORT_PRIVATE_KEYS | REPORT_NOT_ABLE_TO_EXPORT_PRIVATE_KEY,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    };
    let mut saida = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    exportar(&mut saida)?;
    let mut dados = Zeroizing::new(vec![0; saida.cbData as usize]);
    saida.pbData = dados.as_mut_ptr();
    exportar(&mut saida)?;
    dados.truncate(saida.cbData as usize);
    Ok(dados)
}
