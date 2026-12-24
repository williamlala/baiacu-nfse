import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:ffi/ffi.dart';
import 'package:flutter/foundation.dart' show ValueListenable, ValueNotifier;

import '../canal_nucleo.dart';
import '../diagnostico.dart';
import 'canal_servidor.dart';
import 'envio_aos_pedacos.dart';
import 'perfil_servidor.dart';

/// O transporte fica fora do isolate da interface, inclusive durante uma
/// chamada legada que precisa devolver o resultado na mesma pilha.
class NucleoServidor implements ConexaoServidor {
  NucleoServidor._();

  final _entrada = ReceivePort();
  final _pendentes = CanalNucleo();
  final _ids = <int>{};
  final _eventos = StreamController<Map<String, dynamic>>.broadcast();
  final _fim = Completer<void>();
  final _situacao = ValueNotifier(const SituacaoConexao.conectada());
  late final SendPort _pedidos;
  var _pronto = false;
  Isolate? _worker;
  int _proximo = 0;

  /// Fase da conexão: a tela cobre tudo com o aviso de reconexão enquanto ela cai e volta.
  ValueListenable<SituacaoConexao> get situacao => _situacao;

  /// Por que a conexão terminou (vazio: terminou sem explicação, como antes).
  String get mensagemDoFim => _situacao.value.fase == FaseConexao.encerrada
      ? _situacao.value.mensagem
      : '';

  /// Antecipa a próxima tentativa de reconexão.
  void tentarAgora() {
    if (!_fim.isCompleted && _situacao.value.reconectando) {
      _pedidos.send('tentar_agora');
    }
  }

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
        nucleo._pronto = true;
        // O nível do log pode ligar ou desligar o diagnóstico depois da conexão (ele só é
        // conhecido depois do login): a conexão, que roda no outro isolate, fica sabendo.
        Diagnostico.aoMudar = (ativo) {
          if (!nucleo._fim.isCompleted) nucleo._pedidos.send(ativo);
        };
        pronto.complete();
      } else if (mensagem case (
        'situacao',
        final Map<String, dynamic> situacao,
      )) {
        nucleo._situacao.value = SituacaoConexao.deJson(situacao);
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
      // A identificação do computador é lida aqui, uma vez por processo, e vai pronta para o
      // isolate da conexão.
      final dispositivo = await PerfilServidor.dispositivo;
      nucleo._worker = await Isolate.spawn(_servidor, (
        nucleo._entrada.sendPort,
        endereco,
        codigo,
        identificador,
        dispositivo,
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
    // Cancelar uma operação também para o download do arquivo dela, no próximo pedaço.
    if (metodo == 'nucleo.cancelar' && _pronto && !_fim.isCompleted) {
      if (argumentos['ficha'] case final String ficha) {
        _pedidos.send(('cancelar_transferencia', ficha));
      }
    }
    Future<Object?> servidor(String m, Map<String, Object?> a) => rpc<Object?>(m, a);
    final pedido = await pedidoQueCabe(
      servidor,
      await _argumentosComArquivos(metodo, argumentos, servidor, aoAvisar),
      aoAvisar: aoAvisar,
    );
    try {
      final resposta = await _enviar<Map>(
        'aplicativo',
        pedido,
        aoAvisar: aoAvisar,
      );
      // Servidor desde a 1.1.1.2: o arquivo ficou nele (ficha) e é buscado aos pedaços.
      if (resposta['transferencia'] case final Map ficha
          when argumentos['destino'] is String) {
        await _transferir(
          ficha,
          argumentos['destino'] as String,
          argumentos['ficha'] as String? ?? '',
          aoAvisar,
        );
        return resposta['valor'] as T;
      }
      return await _receberArquivo(resposta, argumentos) as T;
    } on ErroNucleo catch (erro) {
      Diagnostico.registrar('rpc', metodo, 'falhou', resultado: erro.tipo);
      rethrow;
    }
  }

  /// Baixa o arquivo da ficha para [destino], no isolate da conexão (a tela não decodifica
  /// nem grava gigabytes). [cancelamento] é a ficha da operação na tela (`nucleo.cancelar`).
  Future<void> _transferir(
    Map ficha,
    String destino,
    String cancelamento,
    void Function(Object?)? aoAvisar,
  ) {
    if (_fim.isCompleted) return Future.error(_desconectado());
    final id = ++_proximo;
    final resposta = _pendentes.preparar<Object?>(id, aoAvisar: aoAvisar);
    _ids.add(id);
    _pedidos.send((
      'transferir',
      id,
      ficha['ficha'] as String,
      (ficha['tamanho'] as num).toInt(),
      destino,
      cancelamento,
    ));
    return resposta;
  }

  T ja<T>(String metodo, Map<String, Object?> argumentos) {
    if (_fim.isCompleted) throw _desconectado();
    // Sem conexão a resposta não chega: não segura a tela esperando.
    if (_situacao.value.reconectando) {
      throw ErroNucleo(
        'ServidorReconectando',
        'Sem conexão com o servidor. Aguarde a reconexão.',
      );
    }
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
      // A conexão continua: se ela tiver caído, o aviso de reconexão aparece sozinho.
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
    if (_situacao.value.fase != FaseConexao.encerrada) {
      _situacao.value = const SituacaoConexao(FaseConexao.encerrada);
    }
    Diagnostico.aoMudar = null;
    final worker = _worker;
    if (_pronto) {
      // O isolate da conexão fecha o WebSocket e termina sozinho. Matar o isolate com a conexão
      // aberta deixava o socket preso no Windows (CLOSE_WAIT) e a conexão viva no servidor até
      // ele desistir, 31 s depois: a tela de acesso testa a conexão a cada 10 s.
      _pedidos.send('fechar');
      Timer(const Duration(seconds: 2), () => worker?.kill());
    } else {
      worker?.kill();
    }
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

Future<void> _servidor(
  (SendPort, String, String, String, String, bool) config,
) async {
  final (responder, endereco, codigo, identificador, dispositivo, diagnostico) =
      config;
  Diagnostico.encaminhar(responder.send, diagnostico);
  PerfilServidor.usarDispositivo(dispositivo);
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
  canal.situacao.listen((s) => responder.send(('situacao', s.json())));
  pedidos.listen((mensagem) async {
    // O isolate da tela avisa quando o nível do log liga ou desliga o diagnóstico.
    if (mensagem is bool) {
      Diagnostico.ativo = mensagem;
      return;
    }
    if (mensagem == 'tentar_agora') {
      canal.tentarAgora();
      return;
    }
    if (mensagem == 'fechar') {
      canal.fechar();
      return;
    }
    if (mensagem case ('cancelar_transferencia', final String ficha)) {
      _transferenciasCanceladas.add(ficha);
      return;
    }
    if (mensagem case (
      'transferir',
      final int id,
      final String ficha,
      final int total,
      final String destino,
      final String cancelamento,
    )) {
      final resposta = await _baixarDaFicha(
        canal,
        ficha,
        total,
        destino,
        cancelamento,
        (aviso) => responder.send((id, {'aviso': aviso})),
      );
      responder.send((id, resposta));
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
  // Deixa sair a última situação (o motivo do fim) antes de o isolate terminar.
  await Future<void>.delayed(Duration.zero);
  pedidos.close();
}

/// Tamanho de cada pedaço pedido ao servidor (o servidor aceita até 8 MiB).
const _pedacoTransferencia = 4 * 1024 * 1024;

/// Operações canceladas na tela enquanto o arquivo delas baixava (isolate da conexão).
final _transferenciasCanceladas = <String>{};

/// Erros em que o mesmo pedaço é pedido de novo: a conexão caiu no meio dele (a resposta, grande,
/// não fica guardada no servidor) ou o servidor estava ocupado.
bool _pedacoRepetivel(String tipo) =>
    tipo == 'ResultadoIncerto' || tipo == 'ServidorOcupado';

/// Baixa o arquivo da ficha aos pedaços, gravando direto num arquivo temporário ao lado do
/// destino, e só no fim troca o destino por ele. Depois de uma queda, continua do último byte
/// gravado (a ficha vale por 30 minutos sem uso). No fim, avisa o servidor (que apaga o
/// arquivo): terminou ou desistiu. Devolve o envelope da resposta.
Future<Map<String, dynamic>> _baixarDaFicha(
  CanalServidor canal,
  String ficha,
  int total,
  String destino,
  String cancelamento,
  void Function(Map<String, Object?>) avisar,
) async {
  final arquivo = File(destino).absolute;
  Directory? pasta;
  RandomAccessFile? saida;
  var concluido = false;
  var feito = 0;
  var ultimoAviso = DateTime.fromMillisecondsSinceEpoch(0);
  void andamento({bool agora = false}) {
    final instante = DateTime.now();
    if (!agora &&
        instante.difference(ultimoAviso) < const Duration(milliseconds: 250)) {
      return;
    }
    ultimoAviso = instante;
    avisar({
      'download': true,
      'etapa': 'Baixando do servidor…',
      'feito': feito,
      'total': total,
      'percentual': total > 0 ? feito * 100 ~/ total : 100,
    });
  }

  Map<String, dynamic> fim;
  try {
    pasta = await Directory(
      '${arquivo.parent.path}${Platform.pathSeparator}',
    ).createTemp('baiacu-transferencia-');
    final temporario = File('${pasta.path}${Platform.pathSeparator}arquivo');
    saida = await temporario.open(mode: FileMode.write);
    andamento(agora: true);
    var tentativas = 0;
    while (feito < total) {
      if (cancelamento.isNotEmpty &&
          _transferenciasCanceladas.contains(cancelamento)) {
        throw ErroNucleo('ExportCancelled', 'Download cancelado.');
      }
      final Map resposta;
      try {
        resposta = await canal.chamar<Map>('aplicativo', {
          'metodo': 'transferencia.ler',
          'parametros': {
            'ficha': ficha,
            'inicio': feito,
            'tamanho': _pedacoTransferencia,
          },
        });
      } on ErroNucleo catch (erro) {
        if (_pedacoRepetivel(erro.tipo) && ++tentativas <= 20) {
          Diagnostico.registrar('transferencia', 'ler', 'repetir', resultado: erro.tipo);
          await Future<void>.delayed(Duration(seconds: tentativas.clamp(1, 5)));
          continue;
        }
        rethrow;
      }
      tentativas = 0;
      final valor = resposta['valor'] as Map;
      final dados = base64Decode(valor['dados'] as String);
      if (dados.isEmpty) {
        throw ErroNucleo(
          'RuntimeError',
          'O arquivo do servidor terminou antes do esperado. Gere o arquivo de novo.',
        );
      }
      await saida.writeFrom(dados);
      feito += dados.length;
      andamento();
    }
    andamento(agora: true);
    await saida.flush();
    await saida.close();
    saida = null;
    await temporario.rename(arquivo.path);
    concluido = true;
    fim = {'ok': null};
  } catch (erro) {
    fim = _envelopeErro(erro);
  } finally {
    try {
      await saida?.close();
    } catch (_) {}
    try {
      await pasta?.delete(recursive: true);
    } catch (_) {}
    _transferenciasCanceladas.remove(cancelamento);
  }
  // O servidor apaga o arquivo: terminou ou desistiu (sem esperar a resposta).
  unawaited(
    canal
        .chamar<Object?>('aplicativo', {
          'metodo': concluido ? 'transferencia.fim' : 'transferencia.cancelar',
          'parametros': {'ficha': ficha},
        })
        .then<Object?>((v) => v, onError: (Object _) => null),
  );
  return fim;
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
  ChamadaServidor servidor,
  void Function(Object?)? aoAvisar,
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
  final destino = argumentos['destino'];
  final porFicha = destino is String && destino.isNotEmpty;
  // Certificado já preparado no cliente (Nucleo._certificadoParaEnvio).
  final pronto = parametros.remove('_arquivo_pronto') as String?;
  // Sem teto: até [maximoNoPedido] o arquivo vai no pedido; maior, sobe antes aos pedaços
  // (envio_aos_pedacos.dart) e o pedido leva a ficha.
  String? conteudo;
  String? ficha;
  if (entrada != null && pronto != null) {
    parametros.remove(entrada);
    if (pronto.length ~/ 4 * 3 > maximoNoPedido) {
      ficha = await enviarAosPedacos(servidor, base64Decode(pronto), aoAvisar: aoAvisar);
    } else {
      conteudo = pronto;
    }
  } else if (entrada != null) {
    final caminho = parametros.remove(entrada) as String?;
    if (caminho == null) throw ErroNucleo('ValueError', 'Selecione o arquivo.');
    final dados = await File(caminho).readAsBytes();
    if (dados.length > maximoNoPedido) {
      ficha = await enviarAosPedacos(servidor, dados, aoAvisar: aoAvisar);
    } else {
      conteudo = base64Encode(dados);
    }
  }
  return {
    'metodo': metodo,
    'parametros': parametros,
    'arquivo': ?conteudo,
    'arquivo_ficha': ?ficha,
    // O arquivo gerado fica no servidor e vem por ficha (servidor desde a 1.1.1.2; os
    // anteriores ignoram e mandam o arquivo inteiro na resposta, até 32 MB).
    if (porFicha) 'transferencia': true,
    if (porFicha) 'nome': destino.split(RegExp(r'[\\/]')).last,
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
