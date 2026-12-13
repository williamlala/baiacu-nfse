{{flutter_js}}
{{flutter_build_config}}
// Desenho pelo CanvasKit (o código do programa continua em WebAssembly). O Skwasm com vários
// threads deixava de desenhar letras e dígitos soltos nos campos ("AVE IDA", "355030") e chegou
// a travar a aba; ver compilacao/compilar_servidor.py (RENDERIZADOR).
_flutter.loader.load({config: {renderer: "canvaskit"}});
