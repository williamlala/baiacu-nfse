/// Ponte com o núcleo em Rust (nucleo.dll): as regras do programa moram lá. Versão do programa
/// para Windows; a do navegador é nucleo_web.dart (as telas importam nucleo.dart).
///
/// `Nucleo.chamar("modulo.funcao", {...})` devolve um Future — o trabalho roda numa thread do
/// núcleo e a tela continua desenhando. `Nucleo.ja(...)` responde na hora e serve só para o
/// que não espera disco nem rede.
library;

import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';

import 'package:ffi/ffi.dart';

import 'acesso/nucleo_servidor.dart';
import 'canal_nucleo.dart';
import 'diagnostico.dart';
import 'trilha.dart';
export 'canal_nucleo.dart' show ErroNucleo, SemEmbrulho, desembrulhar;

/// Erro vindo do núcleo. [tipo] diz o que a tela faz com ele: "ValueError" é mensagem para o
/// usuário; "BancoTrancado" volta para a tela de acesso.
typedef _RetornoC = Void Function(Int64 id, Pointer<Utf8> json);
typedef _IniciarC = Void Function(
  Pointer<Utf8> raiz,
  Pointer<NativeFunction<_RetornoC>> retorno,
);
typedef _IniciarD = void Function(
  Pointer<Utf8> raiz,
  Pointer<NativeFunction<_RetornoC>> retorno,
);
typedef _ChamarC = Void Function(
  Int64 id,
  Pointer<Utf8> metodo,
  Pointer<Utf8> args,
);
typedef _ChamarD = void Function(
  int id,
  Pointer<Utf8> metodo,
  Pointer<Utf8> args,
);
typedef _ChamarJaC = Pointer<Utf8> Function(
  Pointer<Utf8> metodo,
  Pointer<Utf8> args,
);
typedef _LiberarC = Void Function(Pointer<Utf8> p);
typedef _LiberarD = void Function(Pointer<Utf8> p);
typedef _EncerrarC = Void Function();
typedef _EncerrarD = void Function();

class Nucleo {
  Nucleo._();

  static late final DynamicLibrary _lib;
  static late final _ChamarD _chamar;
  static late final _ChamarJaC _chamarJa;
  static late final _LiberarD _liberar;
  static late final NativeCallable<_RetornoC> _retorno;
  static final CanalNucleo _canal = CanalNucleo();
  static int _proximo = 1;
  static bool _encerrado = false;

  static bool modoCliente = false;
  static NucleoServidor? servidor;

  /// Identidade da base do servidor em que o modo cliente entrou (nula fora dele).
  static String? baseServidor;

  /// O que ele oferece além do que os servidores até a 1.1.1.2 tinham (`recursos` da identidade): a tela
  /// esconde o que ele não diz que tem.
  static Set<String> recursosServidor = const {};

  static const _locaisComAutorizacao = {
    'atualizacao.configurar',
    'atualizacao.verificar',
    'atualizacao.baixar',
    'atualizacao.instalar',
    'atualizacao.pelo_instalador',
    'exportacao.zip_anexar',
  };

  static const _importacoesDeCertificado = {
    'cadastro.create_prestador_com_certificado',
    'cadastro.import_certificate',
    'cadastro.import_certificate_procurador',
  };

  /// Modo Cliente: um certificado em formato que o servidor Linux não lê (PBMAC1) ou que só o
  /// Windows abre segue reempacotado daqui, só com a identidade escolhida.
  static Future<Map<String, Object?>> _certificadoParaEnvio(
    String metodo,
    Map<String, Object?> args,
  ) async {
    final caminho = args['caminho'];
    if (!_importacoesDeCertificado.contains(metodo) || caminho is! String) {
      return args;
    }
    final r = await _chamarLocal<Map>('cadastro.pkcs12_para_envio', {
      'caminho': caminho,
      'senha': args['senha'] ?? '',
      if (args['sha256'] != null) 'sha256': args['sha256'],
      '_cliente_local': true,
    }, null);
    final arquivo = r['arquivo'];
    return arquivo is String ? {...args, '_arquivo_pronto': arquivo} : args;
  }

  static final _operacoesLocais = <String, bool>{};
  static late final int Function(Pointer<Utf8>) _ehLocal;

  static bool _localNoCliente(String metodo) =>
      _operacoesLocais.putIfAbsent(metodo, () {
        final texto = metodo.toNativeUtf8();
        try {
          return _ehLocal(texto) != 0;
        } finally {
          malloc.free(texto);
        }
      });

  static NucleoServidor _servidorAtivo() =>
      servidor ??
      (throw ErroNucleo(
        'ServidorDesconectado',
        'A conexão com o servidor foi encerrada.',
      ));

  /// Carrega a biblioteca e diz ao núcleo onde ficam database/, logs/ e configs/.
  static void iniciar(String raiz) {
    // As DLLs do programa moram em data/dll, não ao lado do executável.
    final s = Platform.pathSeparator;
    final pasta = File(Platform.resolvedExecutable).parent.path;
    _lib = DynamicLibrary.open('$pasta${s}data${s}dll${s}nucleo.dll');
    _ehLocal = _lib
        .lookupFunction<
          Uint8 Function(Pointer<Utf8>),
          int Function(Pointer<Utf8>)
        >('nfse_cliente_operacao_local');
    _chamar = _lib.lookupFunction<_ChamarC, _ChamarD>('nfse_chamar');
    _chamarJa = _lib.lookupFunction<_ChamarJaC, _ChamarJaC>('nfse_chamar_ja');
    _liberar = _lib.lookupFunction<_LiberarC, _LiberarD>('nfse_liberar');
    _retorno = NativeCallable<_RetornoC>.listener(_aoResponder);
    final p = raiz.toNativeUtf8();
    _lib.lookupFunction<_IniciarC, _IniciarD>('nfse_iniciar')(
      p,
      _retorno.nativeFunction,
    );
    malloc.free(p);
  }

  static Map<String, dynamic> _ler(Pointer<Utf8> json) {
    try {
      return jsonDecode(json.toDartString()) as Map<String, dynamic>;
    } finally {
      _liberar(json);
    }
  }

  static void _aoResponder(int id, Pointer<Utf8> json) {
    try {
      _canal.responder(id, _ler(json));
    } catch (e, pilha) {
      _canal.falhar(id, e, pilha);
    }
  }

  /// Só o navegador lê do servidor os valores fixos que aqui o núcleo responde na hora.
  static Future<void> lerFixos() async {}
  static void esquecerFixos() {}

  /// O programa vai fechar: o núcleo para de entregar respostas e o retorno é fechado. Sem
  /// isso, uma tarefa que terminasse depois do fim da tela chamaria um `NativeCallable` morto.
  /// Chamadas feitas depois disto nunca respondem. Pode ser chamado mais de uma vez.
  static void encerrar() {
    if (_encerrado) return;
    _encerrado = true;
    try {
      _lib.lookupFunction<_EncerrarC, _EncerrarD>('nfse_encerrar')();
      _retorno.close();
    } catch (_) {
      // Núcleo antigo ou não iniciado: nada a desligar.
    }
  }

  /// Chamada ao núcleo, fora da thread da tela.
  static Future<T> chamar<T>(
    String metodo, [
    Map<String, Object?> args = const {},
  ]) {
    return chamarAcompanhando<T>(metodo, args);
  }

  static Future<T> chamarAcompanhando<T>(
    String metodo,
    Map<String, Object?> args, {
    void Function(Object?)? aoAvisar,
  }) {
    final resposta = _chamarAcompanhando<T>(metodo, args, aoAvisar: aoAvisar);
    // A resposta costuma mudar a tela: a trilha lê de novo o que está à vista.
    if (!Trilha.instalada || metodo.startsWith('registro.')) return resposta;
    return resposta.whenComplete(Trilha.agendar);
  }

  static Future<T> _chamarAcompanhando<T>(
    String metodo,
    Map<String, Object?> args, {
    void Function(Object?)? aoAvisar,
  }) {
    if (modoCliente && !_localNoCliente(metodo)) {
      if (_importacoesDeCertificado.contains(metodo)) {
        return Future.sync(() async {
          final envio = await _certificadoParaEnvio(metodo, args);
          return _servidorAtivo().rpc<T>(metodo, envio, aoAvisar: aoAvisar);
        });
      }
      return Future.sync(
        () => _servidorAtivo().rpc<T>(metodo, args, aoAvisar: aoAvisar),
      );
    }
    if (modoCliente && _locaisComAutorizacao.contains(metodo)) {
      return Future.sync(() async {
        await _servidorAtivo().rpc<Object?>('autorizar_local', {
          'metodo': metodo,
        });
        return _chamarLocal<T>(metodo, {
          ...args,
          '_cliente_local': true,
        }, aoAvisar);
      });
    }
    return _chamarLocal<T>(
      metodo,
      modoCliente ? {...args, '_cliente_local': true} : args,
      aoAvisar,
    );
  }

  static Future<T> _chamarLocal<T>(
    String metodo,
    Map<String, Object?> args,
    void Function(Object?)? aoAvisar,
  ) {
    final argsJson = jsonEncode(args);
    final id = _proximo++;
    final tempo = Diagnostico.ativo ? (Stopwatch()..start()) : null;
    Diagnostico.registrar('nucleo', metodo, 'envio', pedido: id);
    final resultado = _canal.preparar<T>(id, aoAvisar: aoAvisar);
    final m = metodo.toNativeUtf8();
    final a = argsJson.toNativeUtf8();
    try {
      _chamar(id, m, a);
    } catch (e, pilha) {
      _canal.falhar(id, e, pilha);
    } finally {
      malloc.free(m);
      malloc.free(a);
    }
    if (tempo == null) return resultado;
    return resultado.then(
      (valor) {
        Diagnostico.registrar(
          'nucleo',
          metodo,
          'resposta',
          pedido: id,
          tempoUs: tempo.elapsedMicroseconds,
          resultado: 'ok',
        );
        return valor;
      },
      onError: (Object erro, StackTrace pilha) {
        Diagnostico.registrar(
          'nucleo',
          metodo,
          'resposta',
          pedido: id,
          tempoUs: tempo.elapsedMicroseconds,
          resultado: erro is ErroNucleo
              ? erro.tipo
              : erro.runtimeType.toString(),
        );
        Error.throwWithStackTrace(erro, pilha);
      },
    );
  }

  /// Responde na hora quando a operação roda neste computador (modo normal, ou operação local
  /// do modo cliente) e com um Future quando ela vai ao servidor. Quem chama usa `await`: no
  /// modo normal a espera é só uma microtarefa (a tela não perde quadro) e, no cliente, a tela
  /// continua desenhando enquanto o servidor responde, em vez de parar como no [ja].
  static FutureOr<T> agora<T>(
    String metodo, [
    Map<String, Object?> args = const {},
  ]) {
    if (modoCliente && !_localNoCliente(metodo)) {
      return chamar<T>(metodo, args);
    }
    return ja<T>(metodo, args);
  }

  /// Chamada que responde na hora, na thread da tela — só para o que é memória.
  static T ja<T>(String metodo, [Map<String, Object?> args = const {}]) {
    if (modoCliente && !_localNoCliente(metodo)) {
      return _servidorAtivo().ja<T>(metodo, args);
    }
    final m = metodo.toNativeUtf8();
    final a = jsonEncode(modoCliente ? {...args, '_cliente_local': true} : args)
        .toNativeUtf8();
    try {
      return CanalNucleo.abrir(_ler(_chamarJa(m, a))) as T;
    } finally {
      malloc.free(m);
      malloc.free(a);
    }
  }
}

/// Preferências de tela (leitor de PDF, bandeja, animação do login).
///
/// Valem para esta instalação, no modo normal e no cliente: ficam no arquivo de preferências
/// da pasta database (ao lado do programa na versão portátil, em ProgramData na instalada),
/// nunca no banco do servidor, que é de todos os computadores.
abstract final class Preferencias {
  // No modo normal, o prestador só serve para achar o valor antigo: até a 1.0.0.7, o leitor de
  // PDF e a bandeja eram escolhidos por prestador, dentro do banco.
  static Map<String, Object?> _args(String chave, String prestador) => {
    'chave': chave,
    if (!Nucleo.modoCliente && prestador.isNotEmpty) 'prestador': prestador,
  };

  /// Lê fora da thread da tela.
  static Future<String> ler(String chave, {String prestador = ''}) =>
      Nucleo.chamar<String>('preferencias.ler', _args(chave, prestador));

  /// Lê na hora (memória ou arquivo pequeno).
  static String lerJa(String chave, {String prestador = ''}) =>
      Nucleo.ja<String>('preferencias.ler', _args(chave, prestador));

  /// Grava na hora. Lança o erro do núcleo quando não consegue.
  static void gravarJa(String chave, String valor, {String prestador = ''}) {
    Nucleo.ja<Object?>('preferencias.gravar', {
      'chave': chave,
      'valor': valor,
    });
  }
}
