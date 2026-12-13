import 'dart:async';
import 'dart:js_interop';

import 'package:web/web.dart' as web;

import 'transporte_painel.dart';
import 'vigia_desenho_web.dart';

String codigoInstalacao = '';

/// A página foi recarregada sozinha porque o navegador parou de desenhar a tela.
bool painelRecarregadoPeloVigia() => VigiaDoDesenho.foiRecarregado();

void prepararNavegador() {
  final uri = Uri.base;
  final fragmento = uri.fragment;
  if (fragmento.startsWith('instalacao=')) {
    codigoInstalacao = Uri.splitQueryString(fragmento)['instalacao'] ?? '';
    web.window.history.replaceState(null, '', uri.path);
  } else if (uri.queryParameters['instalacao'] case final codigo?) {
    codigoInstalacao = codigo;
    web.window.history.replaceState(null, '', uri.path);
  }
}

Future<TransportePainel> abrirTransporte(IniciarProcesso? iniciar) async {
  // Relativo ao caminho da página (o `<base href>` que o servidor põe no index.html): o
  // painel pode estar na raiz ou em /admin/.
  final base = Uri.parse(web.document.baseURI);
  final uri = Uri(
    scheme: 'wss',
    host: base.host,
    port: base.port,
    path: base.resolve('ws').path,
  );
  final socket = web.WebSocket(uri.toString());
  final abriu = Completer<void>();
  final linhas = StreamController<String>();
  var fechado = false;
  final erro = const FalhaTransportePainel(
    'Não foi possível conectar ao servidor. Confira o endereço e o certificado HTTPS.',
  );
  socket.addEventListener('open', ((web.Event _) => abriu.complete()).toJS);
  socket.addEventListener(
    'message',
    ((web.Event evento) {
      final dados = (evento as web.MessageEvent).data.dartify();
      if (dados is String && !linhas.isClosed) {
        linhas.add(dados);
      }
    }).toJS,
  );
  socket.addEventListener(
    'close',
    ((web.Event _) {
      fechado = true;
      if (!abriu.isCompleted) abriu.completeError(erro);
      unawaited(linhas.close());
    }).toJS,
  );
  try {
    await abriu.future.timeout(const Duration(seconds: 12));
  } on TimeoutException {
    socket.close();
    throw erro;
  }
  return (
    linhas: linhas.stream,
    enviar: (String linha) {
      if (fechado) throw erro;
      try {
        socket.send(linha.toJS);
      } on Object {
        throw erro;
      }
    },
    fechar: () => socket.close(),
  );
}

Future<String?> escolherPasta({String? pastaInicial}) =>
    throw UnsupportedError('Informe o caminho da pasta no servidor.');

Future<String?> salvarArquivo({
  required String titulo,
  String nome = '',
  List<String> extensoes = const [],
}) => throw UnsupportedError('O navegador escolhe a pasta do download.');

Future<ArquivoPainel?> escolherBackup() {
  final entrada = web.HTMLInputElement()
    ..type = 'file'
    ..accept = '.zip,application/zip';
  final resultado = Completer<ArquivoPainel?>();
  entrada.addEventListener(
    'change',
    ((web.Event _) {
      final arquivo = entrada.files?.item(0);
      resultado.complete(
        arquivo == null ? null : (nome: arquivo.name, arquivo: arquivo),
      );
    }).toJS,
  );
  entrada.addEventListener(
    'cancel',
    ((web.Event _) {
      if (!resultado.isCompleted) resultado.complete(null);
    }).toJS,
  );
  entrada.click();
  return resultado.future;
}

/// Tamanho do backup escolhido (o servidor confere se chegou inteiro).
int tamanhoDoBackup(ArquivoPainel arquivo) => (arquivo.arquivo as web.File).size;

/// Pedaço de cada envio: uma queda perde no máximo isto, e o envio continua de onde parou.
const _pedacoEnvio = 8 * 1024 * 1024;

/// Quanto do envio já chegou ao servidor (nulo: não deu para saber agora).
Future<int?> _recebido(String url) async {
  try {
    final resposta = await web.window.fetch(url.toJS).toDart;
    if (!resposta.ok) return null;
    final json = (await resposta.json().toDart).dartify();
    return json is Map ? (json['recebido'] as num?)?.toInt() : null;
  } on Object {
    return null;
  }
}

/// Nome, tamanho e data do arquivo escolhido: o mesmo arquivo escolhido de novo dá o mesmo texto.
String identidadeDoBackup(ArquivoPainel arquivo) {
  final f = arquivo.arquivo as web.File;
  return '${f.name}|${f.size}|${f.lastModified}';
}

/// O backup enviado antes continua inteiro no servidor (não venceu nem foi restaurado)?
Future<bool> backupInteiroNoServidor(String url, int tamanho) async =>
    tamanho > 0 && await _recebido(url) == tamanho;

/// Envia o backup aos pedaços (`POST <url>?inicio=N`). Se a conexão cair, pergunta ao servidor
/// quanto chegou e continua dali: a ficha vale por 30 minutos sem uso, então um envio demorado
/// não se perde. Desiste depois de 12 falhas seguidas (uns 3 minutos sem conseguir enviar).
Future<void> enviarBackup(String url, ArquivoPainel arquivo) async {
  final backup = arquivo.arquivo as web.File;
  final total = backup.size;
  var inicio = 0;
  var falhas = 0;
  while (inicio < total) {
    final fim = (inicio + _pedacoEnvio).clamp(0, total);
    web.Response resposta;
    try {
      resposta = await web.window
          .fetch(
            '$url?inicio=$inicio'.toJS,
            web.RequestInit(method: 'POST', body: backup.slice(inicio, fim)),
          )
          .toDart;
    } on Object {
      if (++falhas > 12) {
        throw const FalhaTransportePainel(
          'A conexão caiu durante o envio do backup e não voltou. Tente de novo.',
        );
      }
      await Future<void>.delayed(Duration(seconds: (falhas * 2).clamp(2, 20)));
      inicio = await _recebido(url) ?? inicio;
      continue;
    }
    if (resposta.ok || resposta.status == 409) {
      // 200: o pedaço chegou; 409: o servidor já tinha outra parte (continua de onde ele diz).
      final json = (await resposta.json().toDart).dartify();
      final recebido = json is Map ? (json['recebido'] as num?)?.toInt() : null;
      if (recebido == null) {
        throw const FalhaTransportePainel('O servidor recusou o envio do backup.');
      }
      if (resposta.ok) falhas = 0;
      inicio = recebido;
      continue;
    }
    if (resposta.status == 403 || resposta.status == 404) {
      throw const FalhaTransportePainel(
        'O envio do backup venceu (30 minutos sem uso). Escolha o arquivo de novo.',
      );
    }
    if (resposta.status == 413) {
      throw const FalhaTransportePainel('O backup é grande demais para o envio.');
    }
    throw const FalhaTransportePainel('O servidor recusou o envio do backup.');
  }
}

void baixarArquivo(String url) {
  final link = web.HTMLAnchorElement()
    ..href = url
    ..download = '';
  link.click();
}
