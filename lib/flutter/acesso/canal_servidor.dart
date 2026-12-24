import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'dart:math';

import '../canal_nucleo.dart';
import '../diagnostico.dart';
import '../trilha.dart';
import 'canal_socket.dart';
import 'credenciais_wts.dart';

/// Código gerado pelo Baiacu NFS-e Server. Ele leva a chave e a impressão digital do
/// certificado; o endereço do servidor vem da rota de cada computador (rede local, VPN,
/// internet).
class CodigoAcesso {
  const CodigoAcesso._(this.chave, this.certificado);

  static const prefixo = 'BAIACU1.';
  static final _chave = RegExp(r'^[A-Za-z0-9_-]{43}$');
  static final _certificado = RegExp(r'^[a-f0-9]{64}$');

  final String chave;
  final String certificado;

  factory CodigoAcesso.ler(String texto) {
    if (texto.startsWith(prefixo) && texto.length <= 1024) {
      try {
        final corpo = utf8.decode(
          base64Url.decode(
            base64Url.normalize(texto.substring(prefixo.length)),
          ),
        );
        if (jsonDecode(corpo)
            case {
              'chave': final String chave,
              'certificado': final String certificado,
            }
            when _chave.hasMatch(chave) && _certificado.hasMatch(certificado)) {
          return CodigoAcesso._(chave, certificado);
        }
      } on FormatException {
        // Mostra a mesma mensagem para qualquer código malformado.
      }
    }
    throw ErroNucleo(
      'CodigoAcessoInvalido',
      'Cole o código de acesso gerado pelo Baiacu NFS-e Server.',
    );
  }
}

Uri destinoRemoto(String texto) {
  const portaPadrao = 8443;
  final destino = texto.trim();
  final ip = InternetAddress.tryParse(destino);
  if (ip?.type == InternetAddressType.IPv6) {
    return Uri(scheme: 'https', host: ip!.address, port: portaPadrao);
  }
  final comEsquema = destino.contains('://');
  final uri = destinoHttps(comEsquema ? destino : 'https://$destino');
  // No esquema HTTPS, o Uri omite uma porta 443 escrita explicitamente.
  final portaInformada =
      comEsquema || Uri.tryParse('baiacu://$destino')?.hasPort == true;
  return portaInformada ? uri : uri.replace(port: portaPadrao);
}

Uri destinoHttps(String endereco) {
  final uri = Uri.tryParse(endereco);
  if (uri == null ||
      (uri.scheme != 'https' && uri.scheme != 'wss') ||
      uri.host.isEmpty ||
      uri.port < 1 ||
      uri.port > 65535 ||
      uri.userInfo.isNotEmpty ||
      uri.hasQuery ||
      uri.hasFragment ||
      (uri.path.isNotEmpty && uri.path != '/')) {
    throw ErroNucleo(
      'EnderecoInvalido',
      'Informe um endereço HTTPS do servidor.',
    );
  }
  return uri;
}

String destinoWts(String texto) {
  final destino = texto.trim();
  final partes = RegExp(
    r'^(?:[a-zA-Z0-9.-]+|\[[a-fA-F0-9:.]+\])(?::([0-9]{1,5}))?$',
  ).firstMatch(destino);
  final portaTexto = partes?.group(1);
  final porta = portaTexto == null ? null : int.parse(portaTexto);
  final uri = Uri.tryParse('rdp://$destino');
  if (partes == null ||
      uri == null ||
      uri.host.isEmpty ||
      (porta != null && (porta < 1 || porta > 65535))) {
    throw ErroNucleo(
      'EnderecoWtsInvalido',
      'Informe o nome ou IP do servidor WTS.',
    );
  }
  return destino;
}

Future<void> testarConexaoWts(String destino) async {
  final endereco = destinoWts(destino);
  final uri = Uri.parse('rdp://$endereco');
  try {
    final teste = await Socket.connect(
      uri.host,
      uri.hasPort ? uri.port : 3389,
      timeout: const Duration(seconds: 4),
    );
    teste.destroy();
  } on SocketException {
    throw ErroNucleo(
      'WtsIndisponivel',
      'O servidor de Área de Trabalho Remota não respondeu.',
    );
  }
}

Future<void> abrirConexaoWts(
  String destino,
  String usuario,
  String senha,
) async {
  if (!Platform.isWindows) {
    throw ErroNucleo(
      'WtsIndisponivel',
      'Abra a Área de Trabalho Remota pelo Windows.',
    );
  }
  final windows = Platform.environment['SystemRoot'];
  if (windows == null) {
    throw ErroNucleo(
      'WtsIndisponivel',
      'Área de Trabalho Remota indisponível.',
    );
  }
  final endereco = destinoWts(destino);
  if (RegExp(r'[\x00-\x1f]').hasMatch(usuario) ||
      (usuario.isEmpty && senha.isNotEmpty)) {
    throw ErroNucleo(
      'UsuarioWtsInvalido',
      'Informe o usuário do Windows para conectar pelo WTS.',
    );
  }
  await testarConexaoWts(endereco);
  final exe = '$windows\\System32\\mstsc.exe';
  if (usuario.isEmpty) {
    await Process.start(exe, ['/v:$endereco'], mode: ProcessStartMode.detached);
    return;
  }
  final configuracao = await Isolate.run(
    () => configuracaoWts(endereco, usuario, senha),
  );
  final pasta = await Directory.systemTemp.createTemp('baiacu-wts-');
  try {
    final arquivo = File('${pasta.path}\\conexao.rdp');
    await arquivo.writeAsBytes(configuracao, flush: true);
    final processo = await Process.start(exe, [arquivo.path]);
    unawaited(processo.stdout.drain<void>());
    unawaited(processo.stderr.drain<void>());
    unawaited(
      processo.exitCode.whenComplete(() => _limparConfiguracaoWts(pasta)),
    );
  } catch (_) {
    await _limparConfiguracaoWts(pasta);
    rethrow;
  }
}

Future<void> _limparConfiguracaoWts(Directory pasta) async {
  try {
    await pasta.delete(recursive: true);
  } on FileSystemException {
    // O arquivo temporário contém apenas a senha protegida pelo Windows.
  }
}

/// O que o canal usa de um WebSocket. No programa, o do dart:io (canal_socket_nativo.dart: código
/// de conexão, certificado fixado, ping); no navegador, o da página, que fala com a ponte do
/// próprio servidor (canal_socket_web.dart).
abstract interface class SocketCanal {
  void add(String quadro);

  /// Uma vez por socket. Depois de [aoFalhar] ou [aoFechar], nada mais chega.
  void ouvir({
    required void Function(Object? mensagem) aoReceber,
    required void Function(Object erro) aoFalhar,
    required void Function() aoFechar,
  });

  Future<void> close();
}


abstract interface class ConexaoServidor {
  Stream<Map<String, dynamic>> get eventos;
  Future<void> get fim;
  Future<T> chamar<T>(String metodo, [Map<String, Object?> args = const {}]);
  void fechar();
}

/// Fase da conexão com o servidor, para o aviso que cobre a tela durante uma queda.
enum FaseConexao { conectada, reconectando, encerrada }

/// O que a tela mostra sobre a conexão. Sai do isolate da conexão para o da tela em [json].
class SituacaoConexao {
  const SituacaoConexao(
    this.fase, {
    this.tentativa = 0,
    this.limiteSegundos = 0,
    this.decorridoMs = 0,
    this.mensagem = '',
  });

  const SituacaoConexao.conectada() : this(FaseConexao.conectada);

  factory SituacaoConexao.deJson(Map<String, dynamic> json) => SituacaoConexao(
    FaseConexao.values.byName(json['fase'] as String),
    tentativa: json['tentativa'] as int? ?? 0,
    limiteSegundos: json['limite'] as int? ?? 0,
    decorridoMs: json['decorrido'] as int? ?? 0,
    mensagem: json['mensagem'] as String? ?? '',
  );

  final FaseConexao fase;

  /// Número da tentativa em andamento (começa em 1).
  final int tentativa;

  /// Quanto o servidor guarda a sessão depois da queda (a regra do painel do servidor).
  final int limiteSegundos;

  /// Tempo desde a queda.
  final int decorridoMs;

  /// Por que a conexão terminou, para a tela de entrada.
  final String mensagem;

  bool get reconectando => fase == FaseConexao.reconectando;

  Map<String, Object?> json() => {
    'fase': fase.name,
    'tentativa': tentativa,
    'limite': limiteSegundos,
    'decorrido': decorridoMs,
    'mensagem': mensagem,
  };
}

class _Pedido {
  _Pedido(this.metodo, this.quadro, {this.log = false});
  final String metodo;
  final String quadro;

  /// Linha(s) de log (`registro.registrar`, direto ou dentro de `aplicativo`).
  final bool log;
  final tempo = Stopwatch()..start();

  /// Hora do pedido: a linha de log que espera a conexão voltar sai com ela no texto.
  final criado = DateTime.now();

  /// Já saiu por uma conexão (a da geração [geracao]).
  bool enviado = false;
  int geracao = 0;

  /// O servidor disse "em andamento" depois de uma queda: a resposta é buscada com
  /// `resultados` até ficar pronta.
  bool noServidor = false;

  /// O prazo já venceu uma vez (a conexão foi refeita para conferir).
  bool expirou = false;
  Timer? prazo;
}

/// Conexão do Modo Cliente com o Baiacu NFS-e Server.
///
/// Depois do login, uma queda da conexão não encerra a sessão: o canal reconecta sozinho na
/// mesma rota, retoma a sessão com o token do login e pergunta ao servidor o que aconteceu com
/// os pedidos que estavam a caminho (`resultados`, servidores depois da 1.1.1.1). A resposta
/// guardada é entregue como se tivesse chegado; o pedido que o servidor nunca recebeu é
/// reenviado; o que ainda está em andamento é acompanhado até terminar. Nada é repetido às
/// cegas. Passado o tempo que o servidor guarda a sessão (`tolerancia_queda`), ou se ele
/// recusar a retomada, a conexão termina como antes.
class CanalServidor implements ConexaoServidor {
  CanalServidor._(this._endereco, this._codigo, this._identificador);

  final String _endereco;
  final String _codigo;
  final String _identificador;
  SocketCanal? _socket;
  int _geracao = 0;
  final _respostas = CanalNucleo();
  final _pendentes = <int, _Pedido>{};

  /// Pedidos do próprio canal (identidade, retomar, resultados) durante a retomada.
  final _internos = <int>{};
  final _eventos = StreamController<Map<String, dynamic>>.broadcast();
  final _situacao = StreamController<SituacaoConexao>.broadcast();
  final _fim = Completer<void>();
  int _id = 0;
  int? _conexao;

  String? _retomada;
  String? _base;
  bool _resultados = false;
  Duration _tolerancia = const Duration(seconds: 90);
  (String, Map<String, Object?>)? _acompanhamento;
  bool _reconectando = false;
  Completer<void>? _tentarAgora;
  Timer? _andamento;
  bool _conferindo = false;

  /// Quanto um pedido espera a resposta antes de o canal conferir com o servidor. Os testes
  /// encurtam.
  static Duration prazoAplicativo = const Duration(seconds: 180);
  static Duration prazoOutros = const Duration(seconds: 15);
  static Duration prazoInterno = const Duration(seconds: 8);

  static const _fatais = {
    'CodigoConexaoInvalido',
    'ComputadorBloqueado',
    'ComputadorPendente',
    'BaseDiferente',
    'SessaoExpirada',
    'OperacaoIndisponivel',
  };

  @override
  Stream<Map<String, dynamic>> get eventos => _eventos.stream;
  @override
  Future<void> get fim => _fim.future;

  /// Mudanças da fase da conexão (queda, tentativas, volta, fim).
  Stream<SituacaoConexao> get situacao => _situacao.stream;

  static String gerarIdentificador() {
    final fonte = Random.secure();
    return List.generate(
      16,
      (_) => fonte.nextInt(256).toRadixString(16).padLeft(2, '0'),
    ).join();
  }

  static Future<CanalServidor> conectar(
    String endereco,
    String codigo,
    String identificador,
  ) async {
    final canal = CanalServidor._(endereco, codigo, identificador);
    canal._ligar(await abrirSocketCanal(endereco, codigo, identificador));
    return canal;
  }

  void _ligar(SocketCanal socket) {
    final geracao = ++_geracao;
    _socket = socket;
    socket.ouvir(
      aoReceber: (mensagem) {
        if (geracao == _geracao) _receber(mensagem);
      },
      aoFalhar: (Object erro) {
        if (geracao != _geracao) return;
        _caiu(
          erro.runtimeType.toString(),
          recusa: erro is ErroNucleo ? erro : null,
        );
      },
      aoFechar: () {
        if (geracao == _geracao) _caiu('socket_encerrado');
      },
    );
  }

  /// A conexão atual não serve mais: a próxima chega por [_reconectar].
  void _soltarSocket() {
    final socket = _socket;
    _socket = null;
    _geracao++;
    if (socket != null) {
      unawaited(socket.close().catchError((Object _) => null));
    }
    for (final id in _internos.toList(growable: false)) {
      _respostas.falhar(id, _desconectado(), StackTrace.current);
    }
    _internos.clear();
  }

  /// [recusa]: o servidor fechou a conexão dizendo por quê (no navegador, a ponte recusa assim:
  /// aguardando aprovação, bloqueado, limite). Antes do login ou quando não adianta insistir, a
  /// conexão termina com esse motivo.
  void _caiu(String motivo, {ErroNucleo? recusa}) {
    if (_fim.isCompleted) return;
    if (recusa != null && (_retomada == null || _fatais.contains(recusa.tipo))) {
      _encerrar(recusa.tipo, mensagem: recusa.msg, erro: recusa);
      return;
    }
    _soltarSocket();
    if (_reconectando) return;
    // Antes do login (ou depois de sair) não há sessão para retomar.
    if (_retomada == null) {
      _encerrar(motivo);
      return;
    }
    unawaited(_reconectar(motivo));
  }

  /// Antecipa a próxima tentativa (botão "Tentar agora").
  void tentarAgora() {
    final agora = _tentarAgora;
    if (agora != null && !agora.isCompleted) agora.complete();
  }

  Future<void> _reconectar(String motivo) async {
    _reconectando = true;
    _andamento?.cancel();
    for (final pedido in _pendentes.values) {
      pedido.prazo?.cancel();
    }
    final queda = Stopwatch()..start();
    Diagnostico.registrar(
      'servidor',
      'conexao',
      'caiu',
      conexao: _conexao,
      resultado: motivo,
    );
    var tentativa = 0;
    while (!_fim.isCompleted) {
      tentativa++;
      _situacao.add(
        SituacaoConexao(
          FaseConexao.reconectando,
          tentativa: tentativa,
          limiteSegundos: _tolerancia.inSeconds,
          decorridoMs: queda.elapsedMilliseconds,
        ),
      );
      try {
        await _retomar();
        await _recuperar();
        if (_fim.isCompleted) return;
        _reconectando = false;
        for (final MapEntry(key: id, value: pedido) in [..._pendentes.entries]) {
          if (!pedido.enviado) _enviar(id, pedido);
        }
        for (final MapEntry(key: id, value: pedido) in _pendentes.entries) {
          _armar(id, pedido);
        }
        _acompanharAndamento();
        Diagnostico.registrar(
          'servidor',
          'conexao',
          'retomada',
          conexao: _conexao,
          tempoUs: queda.elapsedMicroseconds,
          resultado: 'tentativas_$tentativa',
        );
        // A volta leva a tentativa e o tempo da queda, para o aviso e o log.
        _situacao.add(
          SituacaoConexao(
            FaseConexao.conectada,
            tentativa: tentativa,
            limiteSegundos: _tolerancia.inSeconds,
            decorridoMs: queda.elapsedMilliseconds,
          ),
        );
        // As telas recarregam o que pode ter mudado durante a queda.
        _eventos.add({
          'evento': 'reconectado',
          'segundos': queda.elapsed.inSeconds,
          'tentativas': tentativa,
        });
        return;
      } on ErroNucleo catch (erro) {
        if (_fatais.contains(erro.tipo)) {
          _encerrar(erro.tipo, mensagem: _mensagemDeFim(erro));
          return;
        }
        Diagnostico.registrar(
          'servidor',
          'conexao',
          'tentativa',
          resultado: erro.tipo,
        );
      } catch (erro) {
        Diagnostico.registrar(
          'servidor',
          'conexao',
          'tentativa',
          resultado: erro.runtimeType.toString(),
        );
      }
      if (_fim.isCompleted) return;
      _soltarSocket();
      final resta = _tolerancia - queda.elapsed;
      if (resta <= Duration.zero) {
        _encerrar(
          'reconexao_esgotada',
          mensagem:
              'A conexão com o servidor não voltou a tempo. Entre novamente para continuar.',
        );
        return;
      }
      // 0,5 s, 1 s, 2 s e depois a cada 3 s.
      final espera = Duration(
        milliseconds: min(switch (tentativa) {
          1 => 500,
          2 => 1000,
          3 => 2000,
          _ => 3000,
        }, resta.inMilliseconds),
      );
      final agora = _tentarAgora = Completer<void>();
      await Future.any([Future<void>.delayed(espera), agora.future]);
      _tentarAgora = null;
    }
  }

  String _mensagemDeFim(ErroNucleo erro) => switch (erro.tipo) {
    'SessaoExpirada' =>
      'A sessão terminou no servidor (ele pode ter reiniciado). Entre novamente para continuar.',
    'BaseDiferente' =>
      'O endereço do servidor passou a apontar para outra base. Entre novamente.',
    _ => erro.msg,
  };

  /// Nova conexão na mesma rota: mesma base e a sessão do login.
  Future<void> _retomar() async {
    final socket = await abrirSocketCanal(_endereco, _codigo, _identificador);
    if (_fim.isCompleted) {
      unawaited(socket.close().catchError((Object _) => null));
      return;
    }
    _ligar(socket);
    final identidade = await _interno<Map<String, dynamic>>('identidade');
    if (identidade['base'] != _base) {
      throw ErroNucleo(
        'BaseDiferente',
        'O endereço aponta para outra base ou versão do servidor.',
      );
    }
    _lerIdentidade(identidade);
    final acesso = await _interno<Map<String, dynamic>>('retomar', {
      'token': _retomada,
    });
    if (acesso['retomada'] case final String token) _retomada = token;
  }

  /// O que aconteceu com os pedidos que tinham saído pela conexão que caiu.
  Future<void> _recuperar() async {
    final perdidos = [
      for (final MapEntry(key: id, value: pedido) in _pendentes.entries)
        if (pedido.enviado && pedido.geracao != _geracao) id,
    ];
    if (perdidos.isNotEmpty) {
      if (_resultados) {
        await _conferir(perdidos);
      } else {
        // Servidor até a 1.1.1.1: não guarda as respostas.
        for (final id in perdidos) {
          _falhar(
            id,
            'ResultadoIncerto',
            'A conexão caiu durante a operação. Confira o resultado antes de repetir.',
          );
        }
      }
    }
    // O servidor esqueceu o que esta tela acompanhava (é da conexão).
    if (_acompanhamento case (final metodo, final args)) {
      await _interno<Object?>(metodo, args);
    }
  }

  /// [mesmaConexao]: a pergunta é sobre pedidos que saíram pela conexão de agora, que continua
  /// de pé. Ali "não recebido" quer dizer que o pedido ainda espera a vez na fila do servidor
  /// (atrás de outras operações longas): ele não sai de novo, só continua esperando.
  Future<void> _conferir(List<int> ids, {bool mesmaConexao = false}) async {
    final resultado = await _interno<Map<String, dynamic>>('resultados', {
      'pedidos': ids,
    });
    for (final id in ids) {
      final pedido = _pendentes[id];
      if (pedido == null) continue;
      final item = resultado['$id'];
      switch (item is Map ? item['situacao'] : null) {
        case 'pronta':
          _entregar(id, (item as Map)['resposta'] as Map<String, dynamic>);
        case 'em_andamento':
          pedido.noServidor = true;
        case 'nao_recebido' when mesmaConexao && !pedido.noServidor:
          _armar(id, pedido);
        case 'nao_recebido' when pedido.noServidor:
          // Já estava em andamento e o servidor perdeu o rastro dele: repetir às cegas poderia
          // repetir o efeito.
          _falhar(
            id,
            'ResultadoIncerto',
            'O servidor não tem mais o resultado desta operação. Confira antes de repetir.',
          );
        case 'nao_recebido':
          // O servidor nunca recebeu: sai de novo, como se fosse a primeira vez.
          pedido.enviado = false;
          pedido.noServidor = false;
        default:
          _falhar(
            id,
            'ResultadoIncerto',
            'A operação terminou no servidor durante a queda da conexão, mas o resultado não ficou guardado. Confira antes de repetir.',
          );
      }
    }
  }

  /// Busca, a cada segundo, a resposta das operações que continuaram no servidor.
  void _acompanharAndamento() {
    _andamento?.cancel();
    if (!_pendentes.values.any((p) => p.noServidor)) return;
    _andamento = Timer.periodic(const Duration(seconds: 1), (_) async {
      final ids = [
        for (final MapEntry(key: id, value: pedido) in _pendentes.entries)
          if (pedido.noServidor) id,
      ];
      if (ids.isEmpty) {
        _andamento?.cancel();
        return;
      }
      if (_reconectando || _conferindo) return;
      _conferindo = true;
      try {
        await _conferir(ids);
        // "Não recebido" (o servidor esqueceu o pedido, por exemplo depois de vencer o
        // tempo de guarda) sai de novo agora.
        for (final id in ids) {
          final pedido = _pendentes[id];
          if (pedido != null && !pedido.enviado) _enviar(id, pedido);
        }
      } on TimeoutException {
        // Nem a pergunta teve resposta: a conexão está morta sem ter avisado. A retomada
        // confere de novo.
        if (!_reconectando && !_fim.isCompleted) _caiu('tempo_excedido');
      } catch (_) {
        // A conexão caiu de novo: a retomada confere outra vez.
      } finally {
        _conferindo = false;
      }
    });
  }

  Future<T> _interno<T>(
    String metodo, [
    Map<String, Object?> args = const {},
  ]) async {
    final socket = _socket;
    if (socket == null) throw _desconectado();
    final id = ++_id;
    _internos.add(id);
    final resposta = _respostas.preparar<T>(id);
    try {
      socket.add(jsonEncode({'id': id, 'metodo': metodo, 'args': args}));
      return await resposta.timeout(
        prazoInterno,
        onTimeout: () {
          _respostas.falhar(id, _desconectado(), StackTrace.current);
          throw TimeoutException('O servidor não respondeu.');
        },
      );
    } catch (erro, pilha) {
      _respostas.falhar(id, erro, pilha);
      rethrow;
    } finally {
      _internos.remove(id);
    }
  }

  void _lerIdentidade(Map<String, dynamic> identidade) {
    _resultados = identidade['resultados'] == true;
    if (identidade['tolerancia_queda'] case final int segundos
        when segundos > 0) {
      _tolerancia = Duration(seconds: segundos);
    }
  }

  /// O que a retomada precisa saber passa pelo próprio canal.
  void _observar(String metodo, Object? valor) {
    switch (metodo) {
      case 'identidade' when valor is Map<String, dynamic>:
        _base ??= valor['base'] as String?;
        _lerIdentidade(valor);
      case 'entrar' when valor is Map<String, dynamic>:
        _retomada = valor['retomada'] as String?;
      case 'sair':
        _retomada = null;
    }
  }

  @override
  Future<T> chamar<T>(String metodo, [Map<String, Object?> args = const {}]) =>
      chamarAcompanhando<T>(metodo, args);

  Future<T> chamarAcompanhando<T>(
    String metodo,
    Map<String, Object?> args, {
    void Function(Object?)? aoAvisar,
  }) async {
    if (_fim.isCompleted) throw _desconectado();
    if (metodo == 'sair' && _reconectando) {
      // Quem sai durante a queda não espera a volta: a sessão vence sozinha no servidor.
      _retomada = null;
      _encerrar('saiu_durante_queda');
      throw _desconectado();
    }
    if (metodo == 'acompanhar' || metodo == 'parar') {
      _acompanhamento = (metodo, args);
    }
    final id = ++_id;
    final resposta = _respostas.preparar<T>(id, aoAvisar: aoAvisar);
    final pedido = _Pedido(
      metodo,
      jsonEncode({'id': id, 'metodo': metodo, 'args': args}),
      log: metodo == 'registro.registrar' ||
          (metodo == 'aplicativo' && args['metodo'] == 'registro.registrar'),
    );
    _pendentes[id] = pedido;
    Diagnostico.registrar(
      'servidor',
      metodo,
      'envio',
      pedido: id,
      conexao: _conexao,
    );
    // Durante a queda o pedido espera a volta da conexão.
    if (!_reconectando) {
      _enviar(id, pedido);
      _armar(id, pedido);
    }
    final valor = await resposta;
    _observar(metodo, valor);
    return valor;
  }

  void _enviar(int id, _Pedido pedido) {
    final socket = _socket;
    if (socket == null) return;
    pedido.enviado = true;
    pedido.geracao = _geracao;
    try {
      socket.add(_quadroNaHora(pedido));
    } catch (_) {
      _caiu('falha_envio');
    }
  }

  /// O log do servidor grava a hora da chegada. A linha de log que esperou a conexão voltar
  /// (ou saiu de novo depois dela) leva no texto a hora em que foi escrita, para a ordem do log
  /// continuar se entendendo. Os outros pedidos saem como foram montados.
  String _quadroNaHora(_Pedido pedido) {
    if (!pedido.log || DateTime.now().difference(pedido.criado) < Trilha.atrasoAnotado) {
      return pedido.quadro;
    }
    final quadro = jsonDecode(pedido.quadro);
    var args = quadro is Map ? quadro['args'] : null;
    // O Modo Cliente manda as chamadas do programa dentro de `aplicativo`.
    if (pedido.metodo == 'aplicativo' && args is Map) args = args['parametros'];
    if (args is! Map) return pedido.quadro;
    void anotar(Map linha) {
      if (linha['msg'] case final String msg) {
        linha['msg'] = Trilha.comHoraDoAtraso(msg, pedido.criado);
      }
    }

    if (args['linhas'] case final List linhas) {
      for (final linha in linhas) {
        if (linha is Map) anotar(linha);
      }
    } else {
      anotar(args);
    }
    return jsonEncode(quadro);
  }

  /// O prazo de cada pedido corre só com a conexão de pé.
  void _armar(int id, _Pedido pedido) {
    pedido.prazo?.cancel();
    pedido.prazo = Timer(
      pedido.metodo == 'aplicativo' ? prazoAplicativo : prazoOutros,
      () => _expirou(id),
    );
  }

  void _expirou(int id) {
    final pedido = _pendentes[id];
    if (pedido == null || _reconectando || _fim.isCompleted) return;
    final aplicativo = pedido.metodo == 'aplicativo';
    // O servidor confirmou que a operação continua: o acompanhamento busca a resposta, sem
    // prazo, como no modo normal (um pacote de vários GB pode levar muitos minutos).
    if (aplicativo && pedido.noServidor) return;
    if (aplicativo && _resultados && _retomada != null) {
      // Pergunta pela própria conexão em vez de derrubá-la: uma operação longa não é queda.
      unawaited(_perguntar(id));
      return;
    }
    if (!pedido.noServidor && !pedido.expirou) {
      // Sem resposta: a conexão pode estar morta sem ter avisado. Refaz e confere com o
      // servidor em vez de dar o pedido como perdido.
      pedido.expirou = true;
      _caiu('tempo_excedido');
      return;
    }
    _falhar(
      id,
      'ResultadoIncerto',
      'O servidor não respondeu a tempo. Confira o resultado antes de repetir a operação.',
    );
  }

  /// O prazo de uma operação do aplicativo venceu com a conexão de pé: o servidor diz se ela
  /// ainda está em andamento, se já terminou ou se ainda espera a vez. Sem resposta nem a esta
  /// pergunta, a conexão é refeita e a retomada confere de novo.
  Future<void> _perguntar(int id) async {
    try {
      await _conferir([id], mesmaConexao: true);
    } catch (_) {
      if (!_reconectando && !_fim.isCompleted) _caiu('tempo_excedido');
      return;
    }
    final pedido = _pendentes[id];
    Diagnostico.registrar(
      'servidor',
      'aplicativo',
      'prazo',
      pedido: id,
      conexao: _conexao,
      tempoUs: pedido?.tempo.elapsedMicroseconds,
      resultado: pedido == null
          ? 'pronta'
          : pedido.noServidor
              ? 'em_andamento'
              : 'na_fila',
    );
    if (pedido != null && pedido.noServidor) _acompanharAndamento();
  }

  void _falhar(int id, String tipo, String mensagem) {
    final pedido = _pendentes.remove(id);
    if (pedido == null) return;
    pedido.prazo?.cancel();
    _registrarFim(id, pedido, tipo);
    _respostas.falhar(id, ErroNucleo(tipo, mensagem), StackTrace.current);
  }

  void _receber(dynamic mensagem) {
    try {
      final quadro = jsonDecode(mensagem as String) as Map<String, dynamic>;
      if (quadro['id'] case final int id) {
        final resposta = quadro['resposta'] as Map<String, dynamic>;
        if (quadro['conexao'] case final int conexao) {
          _conexao = conexao;
        }
        if (resposta.containsKey('aviso')) {
          // A operação deu notícia (andamento): o prazo dela recomeça.
          final pedido = _pendentes[id];
          if (pedido != null && !pedido.noServidor) _armar(id, pedido);
          _respostas.responder(id, resposta);
          return;
        }
        _entregar(id, resposta);
      } else if (quadro['evento'] is String && !_fim.isCompleted) {
        _eventos.add(quadro);
      }
    } catch (_) {
      _encerrar('protocolo_invalido');
    }
  }

  void _entregar(int id, Map<String, dynamic> resposta) {
    final pedido = _pendentes.remove(id);
    if (pedido != null) {
      pedido.prazo?.cancel();
      final erro = resposta['erro'];
      _registrarFim(
        id,
        pedido,
        erro is Map ? erro['tipo'] as String? ?? 'erro' : 'ok',
      );
    }
    _respostas.responder(id, resposta);
  }

  ErroNucleo _desconectado() => ErroNucleo(
    'ServidorDesconectado',
    'A conexão caiu. Confira os dados do servidor antes de repetir uma gravação.',
  );

  void _registrarFim(int id, _Pedido pedido, String resultado) {
    Diagnostico.registrar(
      'servidor',
      pedido.metodo,
      'resposta',
      pedido: id,
      conexao: _conexao,
      tempoUs: pedido.tempo.elapsedMicroseconds,
      resultado: resultado,
    );
  }

  void _encerrar(String motivo, {String mensagem = '', ErroNucleo? erro}) {
    if (_fim.isCompleted) return;
    _reconectando = false;
    _andamento?.cancel();
    tentarAgora();
    _situacao.add(SituacaoConexao(FaseConexao.encerrada, mensagem: mensagem));
    _fim.complete();
    Diagnostico.registrar(
      'servidor',
      'conexao',
      'encerrada',
      conexao: _conexao,
      resultado: motivo,
    );
    for (final MapEntry(key: id, value: pedido) in _pendentes.entries) {
      pedido.prazo?.cancel();
      _registrarFim(id, pedido, motivo);
      _respostas.falhar(id, erro ?? _desconectado(), StackTrace.current);
    }
    _pendentes.clear();
    _soltarSocket();
    unawaited(_eventos.close());
    unawaited(_situacao.close());
  }

  @override
  void fechar() {
    _retomada = null;
    _encerrar('encerrada_pelo_cliente');
  }
}
