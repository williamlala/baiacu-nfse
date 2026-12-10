import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:ffi/ffi.dart';

import '../canal_nucleo.dart';
import '../diagnostico.dart';
import 'canal_servidor.dart';

/// O transporte fica fora do isolate da interface, inclusive durante uma
/// chamada legada que precisa devolver o resultado na mesma pilha.
class NucleoServidor implements ConexaoServidor {
  NucleoServidor._();

  final _entrada = ReceivePort();
  final _pendentes = CanalNucleo();
  final _ids = <int>{};
  final _eventos = StreamController<Map<String, dynamic>>.broadcast();
  final _fim = Completer<void>();
  late final SendPort _pedidos;
  Isolate? _worker;
  int _proximo = 0;

  static Future<NucleoServidor> conectar(
    String endereco,
    String codigo,
    String identificador,
  ) async {
    final nucleo = NucleoServidor._();
    final pronto = Completer<void>();
    nucleo._entrada.listen((mensagem) {
      if (mensagem is SendPort) {
        nucleo._pedidos = mensagem;
        // O nível do log pode ligar ou desligar o diagnóstico depois da conexão (ele só é
        // conhecido depois do login): a conexão, que roda no outro isolate, fica sabendo.
        Diagnostico.aoMudar = (ativo) {
          if (!nucleo._fim.isCompleted) nucleo._pedidos.send(ativo);
        };
        pronto.complete();
      } else if (mensagem case (
        final int id,
        final Map<String, dynamic> resposta,
      )) {
        if (!resposta.containsKey('aviso')) nucleo._ids.remove(id);
        nucleo._pendentes.responder(id, resposta);
      } else if (mensagem is Map<String, dynamic>) {
        if (!pronto.isCompleted) {
          try {
            CanalNucleo.abrir(mensagem);
            pronto.completeError(_desconectado());
          } catch (erro, pilha) {
            pronto.completeError(erro, pilha);
          }
        } else {
          nucleo._eventos.add(mensagem);
        }
      } else if (mensagem is String && Diagnostico.ativo) {
        Diagnostico.receberLinha(mensagem);
      } else if (mensagem == null) {
        if (!pronto.isCompleted) pronto.completeError(_desconectado());
        nucleo.fechar();
      }
    });
    try {
      nucleo._worker = await Isolate.spawn(_servidor, (
        nucleo._entrada.sendPort,
        endereco,
        codigo,
        identificador,
        Diagnostico.ativo,
      ), onExit: nucleo._entrada.sendPort);
      if (nucleo._fim.isCompleted) nucleo._worker?.kill();
      await pronto.future;
      return nucleo;
    } catch (_) {
      nucleo._entrada.close();
      unawaited(nucleo._eventos.close());
      rethrow;
    }
  }

  @override
  Future<void> get fim => _fim.future;
  @override
  Stream<Map<String, dynamic>> get eventos => _eventos.stream;

  @override
  Future<T> chamar<T>(String metodo, [Map<String, Object?> args = const {}]) =>
      _enviar<T>(metodo, args);

  Future<T> _enviar<T>(
    String metodo,
    Map<String, Object?> args, {
    void Function(Object?)? aoAvisar,
  }) {
    if (_fim.isCompleted) return Future.error(_desconectado());
    final id = ++_proximo;
    final resposta = _pendentes.preparar<T>(id, aoAvisar: aoAvisar);
    _ids.add(id);
    _pedidos.send((id, false, metodo, args));
    return resposta;
  }

  Future<T> rpc<T>(
    String metodo,
    Map<String, Object?> argumentos, {
    void Function(Object?)? aoAvisar,
  }) async {
    final pedido = await _argumentosComArquivos(metodo, argumentos);
    try {
      final resposta = await _enviar<Map>(
        'aplicativo',
        pedido,
        aoAvisar: aoAvisar,
      );
      return await _receberArquivo(resposta, argumentos) as T;
    } on ErroNucleo catch (erro) {
      Diagnostico.registrar('rpc', metodo, 'falhou', resultado: erro.tipo);
      rethrow;
    }
  }

  T ja<T>(String metodo, Map<String, Object?> argumentos) {
    if (_fim.isCompleted) throw _desconectado();
    final id = _CorreioNativo.reservar();
    if (id == 0) throw _desconectado();
    try {
      _pedidos.send((
        id,
        true,
        'aplicativo',
        {'metodo': metodo, 'parametros': argumentos},
      ));
    } catch (_) {
      _CorreioNativo.esperar(id, 0);
      rethrow;
    }
    final resposta = _CorreioNativo.esperar(id, 3000);
    if (resposta == null) {
      fechar();
      throw ErroNucleo(
        'ServidorDesconectado',
        'O servidor demorou a responder. Confira os dados antes de repetir a operação.',
      );
    }
    return (CanalNucleo.abrir(resposta) as Map)['valor'] as T;
  }

  @override
  void fechar() {
    if (_fim.isCompleted) return;
    _fim.complete();
    Diagnostico.aoMudar = null;
    _worker?.kill();
    _entrada.close();
    unawaited(_eventos.close());
    for (final id in _ids) {
      _pendentes.falhar(id, _desconectado(), StackTrace.current);
    }
    _ids.clear();
  }

  static ErroNucleo _desconectado() => ErroNucleo(
    'ServidorDesconectado',
    'A conexão com o servidor foi encerrada.',
  );
}

Future<void> _servidor((SendPort, String, String, String, bool) config) async {
  final (responder, endereco, codigo, identificador, diagnostico) = config;
  Diagnostico.encaminhar(responder.send, diagnostico);
  final CanalServidor canal;
  try {
    canal = await CanalServidor.conectar(endereco, codigo, identificador);
  } catch (erro) {
    responder.send(_envelopeErro(erro));
    return;
  }
  final pedidos = ReceivePort();
  responder.send(pedidos.sendPort);
  canal.eventos.listen(responder.send);
  pedidos.listen((mensagem) async {
    // O isolate da tela avisa quando o nível do log liga ou desliga o diagnóstico.
    if (mensagem is bool) {
      Diagnostico.ativo = mensagem;
      return;
    }
    final (id, sincrono, metodo, args) =
        mensagem as (int, bool, String, Map<String, Object?>);
    Map<String, dynamic> resposta;
    try {
      final valor = await canal.chamarAcompanhando<Object?>(
        metodo,
        args,
        aoAvisar: sincrono
            ? null
            : (aviso) => responder.send((id, {'aviso': aviso})),
      );
      resposta = {'ok': valor};
    } catch (erro) {
      resposta = _envelopeErro(erro);
    }
    if (sincrono) {
      _CorreioNativo.entregar(id, resposta);
    } else {
      responder.send((id, resposta));
    }
  });
  await canal.fim;
  pedidos.close();
}

Map<String, dynamic> _envelopeErro(Object erro) => {
  'erro': erro is ErroNucleo
      ? {'tipo': erro.tipo, 'msg': erro.msg, 'dados': erro.dados}
      : const {
          'tipo': 'ServidorDesconectado',
          'msg': 'Falha ao comunicar com o servidor.',
        },
};

abstract final class _CorreioNativo {
  static final _dll = DynamicLibrary.open(
    '${File(Platform.resolvedExecutable).parent.path}/data/dll/nucleo.dll',
  );
  static final reservar = _dll
      .lookupFunction<Uint64 Function(), int Function()>(
        'nfse_reservar_resposta_remota',
      );
  static final _entregar = _dll
      .lookupFunction<
        Void Function(Uint64, Pointer<Utf8>),
        void Function(int, Pointer<Utf8>)
      >('nfse_entregar_resposta_remota');
  static final _esperar = _dll
      .lookupFunction<
        Pointer<Utf8> Function(Uint64, Uint32),
        Pointer<Utf8> Function(int, int)
      >('nfse_esperar_resposta_remota');
  static final _liberar = _dll
      .lookupFunction<
        Void Function(Pointer<Utf8>),
        void Function(Pointer<Utf8>)
      >('nfse_liberar');

  static void entregar(int id, Map<String, dynamic> resposta) {
    final json = jsonEncode(resposta).toNativeUtf8();
    try {
      _entregar(id, json);
    } finally {
      malloc.free(json);
    }
  }

  static Map<String, dynamic>? esperar(int id, int ms) {
    final json = _esperar(id, ms);
    if (json == nullptr) return null;
    try {
      return jsonDecode(json.toDartString()) as Map<String, dynamic>;
    } finally {
      _liberar(json);
    }
  }
}

Future<Map<String, Object?>> _argumentosComArquivos(
  String metodo,
  Map<String, Object?> argumentos,
) async {
  final entrada = switch (metodo) {
    'cadastro.create_prestador_com_certificado' ||
    'cadastro.import_certificate' ||
    'cadastro.import_certificate_procurador' => 'caminho',
    'clientes.previa_importacao' ||
    'clientes.importar_planilha' ||
    'backup.examinar' => 'origem',
    'cofre.verificar' when argumentos['caminho'] != null => 'caminho',
    _ => null,
  };
  final parametros = {...argumentos}..remove('destino');
  // Certificado já preparado no cliente (Nucleo._certificadoParaEnvio).
  final pronto = parametros.remove('_arquivo_pronto') as String?;
  String? conteudo;
  if (entrada != null && pronto != null) {
    parametros.remove(entrada);
    if (pronto.length ~/ 4 * 3 > 3 * 1024 * 1024) {
      throw ErroNucleo(
        'ValueError',
        'O arquivo excede 3 MB, limite de envio ao servidor.',
      );
    }
    conteudo = pronto;
  } else if (entrada != null) {
    final caminho = parametros.remove(entrada) as String?;
    if (caminho == null) throw ErroNucleo('ValueError', 'Selecione o arquivo.');
    final arquivo = File(caminho);
    if (await arquivo.length() > 3 * 1024 * 1024) {
      throw ErroNucleo(
        'ValueError',
        'O arquivo excede 3 MB, limite de envio ao servidor.',
      );
    }
    final dados = await arquivo.readAsBytes();
    if (dados.length > 3 * 1024 * 1024) {
      throw ErroNucleo(
        'ValueError',
        'O arquivo excede 3 MB, limite de envio ao servidor.',
      );
    }
    conteudo = base64Encode(dados);
  }
  return {
    'metodo': metodo,
    'parametros': parametros,
    if (conteudo != null) 'arquivo': conteudo,
  };
}

Future<Object?> _receberArquivo(
  Map resposta,
  Map<String, Object?> argumentos,
) async {
  final valor = resposta['valor'];
  if (resposta['arquivo'] case final String codificado) {
    final dados = base64Decode(codificado);
    if (argumentos['destino'] case final String destino) {
      final arquivo = File(destino).absolute;
      final pasta = await Directory(
        '${arquivo.parent.path}${Platform.pathSeparator}',
      ).createTemp('baiacu-transferencia-');
      try {
        final temporario = await File('${pasta.path}/arquivo')
            .writeAsBytes(dados, flush: true);
        await temporario.rename(arquivo.path);
      } finally {
        await pasta.delete(recursive: true);
      }
    } else {
      final pasta = await Directory.systemTemp.createTemp('baiacu-danfse-');
      final pdf = await File('${pasta.path}/DANFSe.pdf').writeAsBytes(dados);
      return pdf.path;
    }
  }
  return valor;
}
