/// O WebSocket do Baiacu pelo navegador: fala com a ponte do próprio servidor que serviu a
/// página (`ws` relativo ao `<base href>`). Quem se identifica na porta dos computadores é a
/// ponte, com o cookie deste navegador e a aba informada no endereço (`ws?aba=`); o endereço e
/// o código do programa não são usados aqui. O HTTPS é conferido pelo navegador.
library;

import 'dart:async';
import 'dart:js_interop';

import 'package:web/web.dart' as web;

import '../canal_nucleo.dart';
import 'canal_servidor.dart';

final class _SocketDaPagina implements SocketCanal {
  _SocketDaPagina(this._ws);

  final web.WebSocket _ws;
  void Function(Object? mensagem)? _aoReceber;
  void Function(Object erro)? _aoFalhar;
  void Function()? _aoFechar;
  final _antes = <Object?>[];
  ErroNucleo? _recusa;
  bool _fechado = false;

  void _receber(Object? mensagem) {
    final receber = _aoReceber;
    receber == null ? _antes.add(mensagem) : receber(mensagem);
  }

  void _fechou(int codigo, String motivo) {
    if (_fechado) return;
    _fechado = true;
    _recusa = _recusaDoServidor(codigo, motivo);
    _avisarFim();
  }

  void _avisarFim() {
    final recusa = _recusa;
    if (recusa != null) {
      _aoFalhar?.call(recusa);
    } else {
      _aoFechar?.call();
    }
  }

  @override
  void add(String quadro) {
    if (_fechado) return;
    try {
      _ws.send(quadro.toJS);
    } catch (_) {
      // O socket já fechou: o evento de fechamento avisa o canal.
    }
  }

  @override
  void ouvir({
    required void Function(Object? mensagem) aoReceber,
    required void Function(Object erro) aoFalhar,
    required void Function() aoFechar,
  }) {
    _aoReceber = aoReceber;
    _aoFalhar = aoFalhar;
    _aoFechar = aoFechar;
    // O que chegou entre a abertura e o canal começar a ouvir.
    for (final mensagem in _antes) {
      aoReceber(mensagem);
    }
    _antes.clear();
    if (_fechado) _avisarFim();
  }

  @override
  Future<void> close() async {
    if (_fechado) return;
    _fechado = true;
    _ws.close();
  }
}

/// A ponte fecha com 4000 + o status HTTP da porta dos computadores e o motivo para a tela.
ErroNucleo? _recusaDoServidor(int codigo, String motivo) {
  if (codigo < 4000) return null;
  final tipo = switch (codigo) {
    4401 => 'CodigoConexaoInvalido',
    4403 => 'ComputadorBloqueado',
    4428 => 'ComputadorPendente',
    4429 => 'LimiteDeNavegadores',
    _ => 'ServidorIndisponivel',
  };
  return ErroNucleo(
    tipo,
    motivo.isNotEmpty
        ? motivo
        : 'Não foi possível conectar ao servidor. Tente de novo em instantes.',
  );
}

Future<SocketCanal> abrirSocketCanal(
  String endereco,
  String codigo,
  String identificador,
) async {
  final base = Uri.parse(web.document.baseURI);
  // A aba vai no endereço: a ponte a repassa ao servidor, e a mesma aba em cada reconexão é o
  // que deixa a sessão ser retomada depois de uma queda (sem ela, "entre novamente").
  final aba = RegExp(r'^[0-9a-f]{32}$').hasMatch(identificador) ? identificador : null;
  final uri = Uri(
    scheme: base.scheme == 'http' ? 'ws' : 'wss',
    host: base.host,
    port: base.port,
    path: base.resolve('ws').path,
    queryParameters: aba == null ? null : {'aba': aba},
  );
  final ws = web.WebSocket(uri.toString());
  final socket = _SocketDaPagina(ws);
  final abriu = Completer<void>();
  ws.addEventListener(
    'open',
    ((web.Event _) {
      if (!abriu.isCompleted) abriu.complete();
    }).toJS,
  );
  ws.addEventListener(
    'message',
    ((web.Event evento) {
      final dados = (evento as web.MessageEvent).data.dartify();
      if (dados is String) socket._receber(dados);
    }).toJS,
  );
  ws.addEventListener(
    'close',
    ((web.Event evento) {
      final fechamento = evento as web.CloseEvent;
      socket._fechou(fechamento.code, fechamento.reason);
      if (!abriu.isCompleted) {
        abriu.completeError(
          socket._recusa ??
              ErroNucleo(
                'ServidorIndisponivel',
                'Não foi possível conectar ao servidor. Confira a conexão e tente de novo.',
              ),
        );
      }
    }).toJS,
  );
  try {
    await abriu.future.timeout(const Duration(seconds: 6));
  } on TimeoutException {
    ws.close();
    throw TimeoutException('O servidor não respondeu.');
  }
  return socket;
}
