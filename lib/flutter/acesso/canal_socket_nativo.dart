/// O WebSocket do Modo Cliente no programa (dart:io): código de conexão no cabeçalho,
/// certificado do servidor fixado pelo convite e ping para notar a conexão morta.
library;

import 'dart:async';
import 'dart:io';

import 'package:crypto/crypto.dart';

import '../canal_nucleo.dart';
import 'canal_servidor.dart';
import 'perfil_servidor.dart';

/// Sem pong em dois intervalos, a conexão é dada como perdida.
const _intervaloPing = Duration(seconds: 5);

final class _SocketNativo implements SocketCanal {
  _SocketNativo(this._ws);

  final WebSocket _ws;

  @override
  void add(String quadro) => _ws.add(quadro);

  @override
  void ouvir({
    required void Function(Object? mensagem) aoReceber,
    required void Function(Object erro) aoFalhar,
    required void Function() aoFechar,
  }) {
    _ws.pingInterval = _intervaloPing;
    _ws.listen(aoReceber, onError: aoFalhar, onDone: aoFechar, cancelOnError: true);
  }

  @override
  Future<void> close() async {
    await _ws.close();
  }
}

Future<SocketCanal> abrirSocketCanal(
  String endereco,
  String codigo,
  String identificador,
) async => _SocketNativo(await _abrir(endereco, codigo, identificador));

Future<WebSocket> _abrir(
  String endereco,
  String codigo,
  String identificador,
) async {
  final convite = codigo.startsWith(CodigoAcesso.prefixo)
      ? CodigoAcesso.ler(codigo)
      : null;
  if (endereco.isEmpty) {
    throw ErroNucleo(
      'EnderecoInvalido',
      'Informe o endereço do servidor na rota de conexão.',
    );
  }
  final uri = destinoHttps(endereco);
  final ca = Platform.environment['BAIACU_CLIENTE_CA_PEM'];
  SecurityContext? seguranca;
  if (convite != null) {
    seguranca = SecurityContext(withTrustedRoots: false);
  } else if (ca != null && ca.isNotEmpty) {
    try {
      seguranca = SecurityContext(withTrustedRoots: true)
        ..setTrustedCertificatesBytes(await File(ca).readAsBytes());
    } on Exception {
      throw ErroNucleo(
        'CertificadoInvalido',
        'Não foi possível carregar a autoridade certificadora do cliente.',
      );
    }
  }
  final http = HttpClient(context: seguranca)
    ..connectionTimeout = const Duration(seconds: 4);
  if (convite != null) {
    http.findProxy = (_) => 'DIRECT';
    http.badCertificateCallback = (cert, host, port) {
      final agora = DateTime.now();
      return host == uri.host &&
          port == uri.port &&
          !agora.isBefore(cert.startValidity) &&
          agora.isBefore(cert.endValidity) &&
          sha256.convert(cert.der).toString() == convite.certificado;
    };
  }
  try {
    return await WebSocket.connect(
      uri.replace(scheme: 'wss', path: '/v1/baiacu').toString(),
      customClient: http,
      headers: {
        HttpHeaders.authorizationHeader: 'Bearer ${convite?.chave ?? codigo}',
        'x-baiacu-cliente': identificador,
        'x-baiacu-dispositivo': await PerfilServidor.dispositivo,
        'x-baiacu-nome-pc': Platform.localHostname.replaceAll(
          RegExp(r'[^a-zA-Z0-9._-]'),
          '_',
        ),
        // Para a lista de dispositivos do painel do servidor.
        'x-baiacu-versao': await _versaoDoPrograma(),
        'x-baiacu-sistema': _textoDeCabecalho(
          Platform.operatingSystemVersion,
        ),
      },
    ).timeout(
      const Duration(seconds: 6),
      onTimeout: () {
        http.close(force: true);
        throw TimeoutException('O servidor não respondeu.');
      },
    );
  } on WebSocketException catch (erro) {
    if (erro.httpStatusCode == 401) {
      throw ErroNucleo(
        'CodigoConexaoInvalido',
        'O servidor recusou o código de conexão.',
      );
    }
    if (erro.httpStatusCode == 428) {
      throw ErroNucleo(
        'ComputadorPendente',
        'Este computador aguarda aprovação no painel do servidor.',
      );
    }
    if (erro.httpStatusCode == 403) {
      throw ErroNucleo(
        'ComputadorBloqueado',
        'Este computador está impedido de acessar o servidor.',
      );
    }
    rethrow;
  } finally {
    http.close();
  }
}

String? _versao;

/// Versão do pacote instalado (release-version.txt, ao lado do executável). Vazia em
/// desenvolvimento.
Future<String> _versaoDoPrograma() async {
  if (_versao case final String versao) return versao;
  try {
    final arquivo = File(
      '${File(Platform.resolvedExecutable).parent.path}${Platform.pathSeparator}release-version.txt',
    );
    _versao = _textoDeCabecalho(await arquivo.readAsString());
  } on FileSystemException {
    _versao = '';
  }
  return _versao!;
}

/// Cabeçalhos HTTP aceitam só texto ASCII visível.
String _textoDeCabecalho(String texto) {
  final limpo = texto
      .replaceAll(RegExp(r'[^\x20-\x7E]'), '')
      .replaceAll('"', '')
      .trim();
  return limpo.length > 120 ? limpo.substring(0, 120) : limpo;
}
