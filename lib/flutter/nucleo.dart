/// Ponte da tela com o núcleo. No programa, a biblioteca nativa (nucleo_nativo.dart: nucleo.dll,
/// as regras moram lá); no navegador, o Baiacu NFS-e Server pelo WebSocket da página
/// (nucleo_web.dart). As telas importam só este arquivo.
library;

export 'nucleo_nativo.dart' if (dart.library.js_interop) 'nucleo_web.dart';
