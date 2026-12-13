/// Conexão do Modo Cliente com o Baiacu NFS-e Server. No programa, num isolate próprio
/// (nucleo_servidor_nativo.dart); no navegador, pela página (nucleo_servidor_web.dart).
library;

export 'nucleo_servidor_nativo.dart'
    if (dart.library.js_interop) 'nucleo_servidor_web.dart';
