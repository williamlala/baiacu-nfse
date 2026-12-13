/// Seletores de arquivos e pastas: as janelas do Windows no programa; no navegador, a versão
/// web (o navegador decide onde baixar).
library;

export 'arquivos_nativo.dart' if (dart.library.js_interop) 'arquivos_web.dart';
