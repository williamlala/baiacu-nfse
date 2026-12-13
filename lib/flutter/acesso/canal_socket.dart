/// Como o canal do Modo Cliente abre o WebSocket: no programa, pelo dart:io; no navegador, pela
/// página, até a ponte do próprio servidor.
library;

export 'canal_socket_nativo.dart'
    if (dart.library.js_interop) 'canal_socket_web.dart';
