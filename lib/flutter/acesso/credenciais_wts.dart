/// Credenciais protegidas do Windows (DPAPI) e o arquivo .rdp do acesso WTS. No navegador não
/// há DPAPI nem WTS: a versão web recusa com o motivo.
library;

export 'credenciais_wts_nativo.dart'
    if (dart.library.js_interop) 'credenciais_wts_web.dart';
