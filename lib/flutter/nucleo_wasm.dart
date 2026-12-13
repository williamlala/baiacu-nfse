/// O núcleo do Baiacu em WebAssembly (`rust/src/wasm.rs`): as operações puras do programa
/// (textos, aparência, e-mail, busca, escolhas do cadastro) com o MESMO código Rust do Windows,
/// respondidas na hora, sem ir ao servidor. As que ele não conhece vão ao servidor, como no
/// Modo Cliente. Só no navegador.
library;

import 'dart:convert';
import 'dart:js_interop';
import 'dart:typed_data';

import 'package:web/web.dart' as web;

import 'canal_nucleo.dart';

@JS('WebAssembly.instantiateStreaming')
external JSPromise<_Instanciado> _instanciar(
  JSPromise<web.Response> resposta,
  JSObject importacoes,
);

extension type _Instanciado(JSObject _) implements JSObject {
  external _Instancia get instance;
}

extension type _Instancia(JSObject _) implements JSObject {
  external _Exportacoes get exports;
}

extension type _Memoria(JSObject _) implements JSObject {
  external JSArrayBuffer get buffer;
}

extension type _Exportacoes(JSObject _) implements JSObject {
  external _Memoria get memory;
  external int nfse_alocar(int tamanho);
  external void nfse_liberar(int ponteiro, int tamanho);
  external int nfse_resposta();
  external int nfse_metodos();
  external void nfse_hoje(int ano, int mes, int dia);
  external int nfse_chamar(
    int metodo,
    int metodoTamanho,
    int args,
    int argsTamanho,
  );
}

/// Uma janela sobre a memória do núcleo.
@JS('Uint8Array')
extension type _Janela._(JSUint8Array _) implements JSUint8Array {
  external factory _Janela(JSArrayBuffer memoria, int inicio, int tamanho);
  external void set(JSUint8Array origem);
}

abstract final class NucleoWasm {
  static _Exportacoes? _nucleo;
  static Set<String> _metodos = const {};

  /// Carrega `nucleo.wasm` (ao lado da página). Sem ele, tudo vai ao servidor e o que só
  /// responde na hora avisa que ainda não está disponível no navegador.
  static Future<void> carregar([String endereco = 'nucleo.wasm']) async {
    try {
      final carregado = await _instanciar(
        web.window.fetch(endereco.toJS),
        JSObject(),
      ).toDart;
      final nucleo = carregado.instance.exports;
      _nucleo = nucleo;
      final lista = jsonDecode(_ler(nucleo, nucleo.nfse_metodos())) as List;
      _metodos = {for (final m in lista) m as String};
    } catch (erro) {
      _nucleo = null;
      _metodos = const {};
      web.console.warn('Baiacu: o núcleo do navegador não carregou ($erro).'.toJS);
    }
  }

  /// O núcleo do navegador responde este método?
  static bool atende(String metodo) => _metodos.contains(metodo);

  /// Chama o núcleo (síncrono) e devolve o valor, ou lança o [ErroNucleo] dele.
  static Object? chamar(String metodo, Map<String, Object?> args) {
    final nucleo = _nucleo!;
    // O núcleo do navegador não tem relógio: as tabelas vigentes dependem da data de hoje.
    final hoje = DateTime.now();
    nucleo.nfse_hoje(hoje.year, hoje.month, hoje.day);
    final nome = utf8.encode(metodo);
    final dados = utf8.encode(jsonEncode(args));
    final pNome = nucleo.nfse_alocar(nome.length);
    final pDados = nucleo.nfse_alocar(dados.length);
    try {
      _escrever(nucleo, pNome, nome);
      _escrever(nucleo, pDados, dados);
      final tamanho = nucleo.nfse_chamar(
        pNome,
        nome.length,
        pDados,
        dados.length,
      );
      return CanalNucleo.abrir(
        jsonDecode(_ler(nucleo, tamanho)) as Map<String, dynamic>,
      );
    } finally {
      nucleo.nfse_liberar(pNome, nome.length);
      nucleo.nfse_liberar(pDados, dados.length);
    }
  }

  // A memória pode crescer a cada chamada: a janela é aberta de novo cada vez.
  static void _escrever(_Exportacoes nucleo, int ponteiro, Uint8List dados) {
    if (dados.isEmpty) return;
    _Janela(nucleo.memory.buffer, ponteiro, dados.length).set(dados.toJS);
  }

  static String _ler(_Exportacoes nucleo, int tamanho) {
    if (tamanho == 0) return '';
    final inicio = nucleo.nfse_resposta();
    return utf8.decode(
      _Janela(nucleo.memory.buffer, inicio, tamanho).toDart,
    );
  }
}
