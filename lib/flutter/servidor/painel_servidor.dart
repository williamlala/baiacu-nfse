import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../acesso/acesso.dart'
    show
        FundoAcesso,
        LoginBaiacu,
        RedefinirMaster,
        loginMax,
        mascaraLogin,
        nomeMax,
        textoSenhaMestra;
import '../app/codigo_autorizacao_formato.dart'
    show explicacaoCodigo, mascaraCodigo, tamanhoCodigo;
import '../app/dialogo.dart';
import '../diagnostico.dart';
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart'
    show rotuloTolerancia, segundosDaTolerancia, textoDaTolerancia, toleranciaEmMinutos;
import '../kit/tabela.dart' show estiloBotaoDaLinha;
import 'mapa_computadores.dart';
import 'operacoes_servidor.dart';
import 'ponte_servidor.dart';
import 'plataforma_painel.dart';

/// A ponte que o painel abriu: é por ela que a trilha da tela manda as linhas ao log do
/// servidor (a trilha é ligada na partida do painel, em main.dart).
PonteServidor? _ponteDaTrilha;

/// O que cada nível do log grava, dito para quem escolhe no painel.
String _explicacaoNivelLog(String nivel) => switch (nivel) {
  'debug' =>
    'Debug: também o diagnóstico detalhado do servidor, como o tempo de cada pedido dos computadores e do banco. Use quando o suporte pedir.',
  'debug_trilha' =>
    'Debug + trilha da tela: também cada clique e tudo o que apareceu na tela, no painel e em todos os computadores clientes. O log cresce bem mais rápido: use por um período e volte ao normal.',
  _ =>
    'Normal: erros, avisos e o que o servidor fez (conexões, emissões, consultas, mudanças de configuração). Recomendado no dia a dia.',
};

/// Destino da trilha da tela no painel: o log do servidor, pela ponte.
Future<void> registrarTelaDoPainel(List<Map<String, String>> linhas) async {
  final ponte = _ponteDaTrilha;
  if (ponte == null || ponte.encerrada) {
    throw const ErroPainel('A conexão com o serviço foi encerrada.');
  }
  await ponte.pedir<Object?>('registrar_tela', {'linhas': linhas});
}

/// Painel do Baiacu NFS-e Server: o mapa dos computadores e as operações em tempo real.
/// O serviço funciona com ou sem o painel aberto; o painel só acompanha e configura.
class PainelServidor extends StatefulWidget {
  const PainelServidor({
    super.key,
    this.iniciarProcesso,
    this.escolherArquivoDeBackup = escolherBackup,
  });

  final IniciarProcesso? iniciarProcesso;

  /// Escolhe o .zip a restaurar (o seletor do Windows ou o do navegador; os testes trocam).
  final Future<ArquivoPainel?> Function() escolherArquivoDeBackup;

  @override
  State<PainelServidor> createState() => _PainelServidorState();
}

const _limiteOperacoes = 400;

class _PainelServidorState extends State<PainelServidor> {
  PonteServidor? _ponte;
  String? _falhaPonte;
  Timer? _relogio;
  bool _consultando = false;
  bool _descartando = false;

  /// Situação do serviço no Windows: ausente, parado, iniciando, em_execucao ou parando.
  String _servico = '';

  /// O que o serviço está fazendo: aguardando_configuracao, iniciando, em_execucao ou falha.
  String _fase = '';
  String _mensagemFase = '';
  String? _aviso;
  bool _configurado = false;
  int _porta = 8443;
  String? _database;
  bool _painelWebAtivo = false;
  bool _servidorWindows = true;
  bool _editarPainelWeb = false;
  String _enderecoWebSalvo = '';
  int _portaWebSalva = 8444;

  /// Onde a porta WEB escuta de verdade, como o serviço informou, ou por que não conseguiu.
  String _escutaWeb = '';
  bool _escutaWebFalhou = false;
  final _enderecoWeb = TextEditingController();
  final _portaWeb = TextEditingController(text: '8444');

  /// Baiacu Cliente WEB (o Baiacu no navegador): o que está salvo no serviço.
  bool _baiacuWebAtivo = false;
  bool _baiacuWebInstalado = false;
  int _limiteWebSalvo = 20;
  String _caminhoWebSalvo = '/baiacu/';
  String _caminhoPainelSalvo = '/';
  bool _editarBaiacuWeb = false;
  final _limiteWeb = TextEditingController(text: '20');
  final _caminhoWeb = TextEditingController(text: '/baiacu/');
  final _caminhoPainel = TextEditingController(text: '/');

  /// Onde "Criar novo database" cria quando ninguém escolhe a pasta, e se ela está livre.
  String? _pastaPadrao;
  bool _pastaPadraoLivre = true;
  String _versao = '';
  String? _logs;
  String? _logsPainel;
  bool _aprovar = false;
  var _computadores = <DispositivoServidor>[];
  final _operacoes = <OperacaoServidor>[];
  int _seq = 0;

  String? _codigo;
  final _codigoCopiado = MarcaCopiado();
  static const _codigoOculto = '••••••••••••••••••••••••';
  final _mascaraCodigo = TextEditingController(text: _codigoOculto);

  /// O "olho" do código de acesso: mostra o código no campo até a janela fechar.
  bool _codigoVisivel = false;
  final _campoPorta = TextEditingController();
  final _busca = TextEditingController();

  /// Uma ação que mexe no serviço está em andamento (com o texto do que acontece).
  String? _ocupado;
  Map<String, dynamic>? _atualizacao;

  /// O relógio do computador do servidor está errado: a frase pronta, que vem do servidor.
  String? _avisoRelogio;
  String? _etapaAtualizacao;

  Dialogo? _janelaConfiguracao;
  Dialogo? _janelaDispositivos;

  /// Regras que valem para todos os computadores (ambiente fixo, sincronização do Cofre).
  Map<String, dynamic> _regras = const {};

  /// Configuração e ocupação dos logs do serviço.
  Map<String, dynamic> _logsServico = const {};

  final _cofreAmbientes = Suspensa(
    opcoes: const [
      Opcao('atual', 'Somente o ambiente em uso'),
      Opcao('ambos', 'Produção e homologação'),
    ],
  );
  final _cofreIntervalo = Suspensa();
  final _campoTolerancia = TextEditingController();
  final _unidadeTolerancia = Suspensa(
    opcoes: const [Opcao('s', 'Segundos'), Opcao('min', 'Minutos')],
  );
  final _logsTamanho = Suspensa();
  final _logsPrazo = Suspensa();
  final _logsNivel = Suspensa();

  /// Último usuário de nível 4 usado nas janelas do database (a senha nunca fica guardada).
  String _ultimoLogin = '';

  /// Quem entrou no painel (login, nome e nível), como a ponte informa a cada consulta.
  Map<String, dynamic>? _usuario;
  String _mensagemLogin = '';
  bool _entrando = false;

  /// A tela de login mostra a redefinição do master pela senha mestra.
  bool _redefinindoMaster = false;

  /// Aviso que fica na tela de login depois de uma operação que encerra a sessão (restaurar um
  /// backup troca os usuários): a janela do resultado se fecharia junto com a sessão. `feito`:
  /// o resultado de uma operação que deu certo (faixa com ✓); senão, um aviso do que aconteceu
  /// (a conexão caiu, a página recarregou), na faixa laranja com o ícone de informação.
  ({String texto, bool feito})? _avisoLogin;

  /// O database configurado abre (há usuários para entrar e confirmar alterações).
  bool _databaseOk = true;

  /// Confirmação de nível 4: o código que o serviço devolveu e até quando ele vale.
  String? _autorizacao;
  DateTime _autorizacaoAte = DateTime(0);

  /// O backup que o navegador enviou (ou está enviando) ao servidor. Se a restauração não
  /// acontecer (senha mestra errada, ou a conexão caiu e o painel voltou ao login), escolher o
  /// mesmo arquivo de novo usa o que já está no servidor, sem enviar tudo outra vez: ele fica lá
  /// até 30 minutos sem uso.
  ({String identidade, String nome, Future<String> ficha})? _backupEnviado;

  bool get _emExecucao => _servico == 'em_execucao';
  bool get _recebendo => _emExecucao && _fase == 'em_execucao';

  /// O database está aberto no serviço: em execução ou com o servidor pausado (Linux). O
  /// backup e a conferência das notas funcionam nos dois casos.
  bool get _bancoAberto =>
      _emExecucao && (_fase == 'em_execucao' || _fase == 'pausado');

  /// No navegador, o servidor que reinicia (porta, database, backup, reinício) derruba a
  /// conexão: o painel volta ao login e reconecta sozinho, de tempos em tempos.
  Timer? _reconexao;
  int _tentativasReconexao = 0;
  static const _limiteReconexao = 40;

  @override
  void initState() {
    super.initState();
    Diagnostico.ativarServidor();
    Diagnostico.registrar('servidor', 'painel', 'aberto');
    if (painelRecarregadoPeloVigia()) {
      Diagnostico.registrar('servidor', 'painel', 'recarregado_pelo_vigia');
      _avisoLogin = (
        texto:
            'A página foi recarregada sozinha porque o navegador parou de desenhar a tela (isso acontece quando a placa de vídeo do computador reinicia). Entre de novo para continuar.',
        feito: false,
      );
    }
    unawaited(_abrirPonte());
  }

  @override
  void dispose() {
    _descartando = true;
    _relogio?.cancel();
    _reconexao?.cancel();
    _ponte?.fechar();
    _codigoCopiado.dispose();
    for (final campo in [
      _mascaraCodigo,
      _campoPorta,
      _busca,
      _enderecoWeb,
      _portaWeb,
      _limiteWeb,
      _caminhoWeb,
      _caminhoPainel,
      _campoTolerancia,
    ]) {
      campo.dispose();
    }
    for (final lista in [
      _cofreAmbientes,
      _cofreIntervalo,
      _unidadeTolerancia,
      _logsTamanho,
      _logsPrazo,
      _logsNivel,
      _partesBackup,
    ]) {
      lista.dispose();
    }
    super.dispose();
  }

  void _redesenhar() {
    if (!mounted) return;
    setState(() {});
    _janelaConfiguracao
      ?..largura = _larguraConfiguracao
      ..atualizar();
    _janelaDispositivos?.atualizar();
    // O estado do serviço mudou na tela: a trilha lê o que está à vista.
    Trilha.agendar();
  }

  Future<void> _abrirPonte() async {
    _reconexao?.cancel();
    _reconexao = null;
    setState(() => _falhaPonte = null);
    try {
      final ponte = await PonteServidor.abrir(widget.iniciarProcesso, () {
        _ponteDaTrilha = null;
        if (!mounted || _descartando) return;
        _relogio?.cancel();
        _ponte = null;
        if (kIsWeb) {
          _conexaoWebCaiu();
          return;
        }
        _falhaPonte ??= 'A conexão com o serviço foi encerrada.';
        _redesenhar();
      });
      if (!mounted) {
        ponte.fechar();
        return;
      }
      ponte.aoMudarPermissao = _redesenhar;
      _ponte = ponte;
      _ponteDaTrilha = ponte;
      _tentativasReconexao = 0;
      _relogio = Timer.periodic(
        const Duration(seconds: 1),
        (_) => _consultar(),
      );
      await _consultar();
    } on ErroPainel catch (erro) {
      if (!mounted) return;
      if (kIsWeb && _tentativasReconexao < _limiteReconexao) {
        // Sem resposta (o servidor ainda está reiniciando): tenta de novo daqui a pouco.
        _agendarReconexao();
        _redesenhar();
      } else {
        setState(() => _falhaPonte = erro.mensagem);
      }
    }
  }

  /// No navegador a conexão é com o próprio servidor: se ela cai, a sessão acabou (o servidor
  /// reinicia para aplicar porta, database, backup e reinício). As janelas abertas eram do
  /// login anterior e fecham; nada do que estava na tela vale até a resposta nova; a tela volta
  /// ao login e o painel reconecta sozinho.
  void _conexaoWebCaiu() {
    final estavaDentro = _usuario != null;
    // A restauração estava em andamento (o envio do backup segue sozinho).
    final backup = _ocupado != null ? _backupEnviado?.nome : null;
    _usuario = null;
    _depoisDeSair();
    _servico = '';
    _fase = '';
    _mensagemFase = '';
    if (estavaDentro) {
      _avisoLogin ??= (
        texto: backup == null
            ? 'A conexão com o servidor caiu. Ele reinicia para aplicar algumas alterações: entre de novo para continuar.'
            : 'A conexão com o servidor caiu durante a restauração do backup $backup. Entre de novo e clique em Restaurar backup com o mesmo arquivo: se ele ainda estiver no servidor (fica 30 minutos), não precisa ser enviado outra vez.',
        feito: false,
      );
    }
    _tentativasReconexao = 0;
    _agendarReconexao();
    _redesenhar();
  }

  void _agendarReconexao() {
    _reconexao?.cancel();
    _tentativasReconexao++;
    _reconexao = Timer(const Duration(seconds: 3), () {
      _reconexao = null;
      if (mounted && !_descartando && _ponte == null) unawaited(_abrirPonte());
    });
  }

  Future<void> _consultar() async {
    final ponte = _ponte;
    if (ponte == null || _consultando || ponte.semPermissao != null) return;
    _consultando = true;
    try {
      final estado = await ponte.pedir<Map<String, dynamic>>('estado', {
        'desde': _seq,
      });
      if (estado != null && mounted) _aplicar(estado);
    } on ErroPainel catch (erro) {
      if (mounted && _aviso != erro.mensagem) {
        _aviso = erro.mensagem;
        _redesenhar();
      }
    } finally {
      _consultando = false;
    }
  }

  void _aplicar(Map<String, dynamic> estado) {
    var mudou = false;
    _servidorWindows = estado['plataforma'] != 'linux';
    void definir<T>(T atual, T novo, void Function(T) guardar) {
      if (atual != novo) {
        guardar(novo);
        mudou = true;
      }
    }

    definir(_servico, estado['servico'] as String? ?? '', (v) => _servico = v);
    final situacao = estado['situacao'] as Map<String, dynamic>?;
    definir(
      _fase,
      _emExecucao ? (situacao?['fase'] as String? ?? '') : '',
      (v) => _fase = v,
    );
    definir(
      _mensagemFase,
      situacao?['mensagem'] as String? ?? '',
      (v) => _mensagemFase = v,
    );
    definir(_aviso, estado['aviso'] as String?, (v) => _aviso = v);
    // Sem a chave (servidor ocupado com uma operação demorada), vale o que já se sabia.
    if (!_emExecucao || estado.containsKey('relogio')) {
      final relogio = _emExecucao ? estado['relogio'] : null;
      definir(
        _avisoRelogio,
        relogio is Map ? relogio['aviso'] as String? : null,
        (v) {
          _avisoRelogio = v;
          Diagnostico.registrar('servidor', 'relogio', v == null ? 'aviso_saiu' : 'aviso_na_tela');
        },
      );
    }
    definir(
      _configurado,
      estado['configurado'] == true,
      (v) => _configurado = v,
    );
    definir(_porta, estado['porta'] as int? ?? 8443, (v) => _porta = v);
    definir(_database, estado['database'] as String?, (v) => _database = v);
    if (estado['painel_web'] case final Map<String, dynamic> web) {
      definir(
        _painelWebAtivo,
        web['ativo'] == true,
        (v) => _painelWebAtivo = v,
      );
      definir(
        _enderecoWebSalvo,
        web['endereco'] as String? ?? '',
        (v) => _enderecoWebSalvo = v,
      );
      definir(
        _portaWebSalva,
        web['porta'] as int? ?? 8444,
        (v) => _portaWebSalva = v,
      );
      definir(
        _caminhoPainelSalvo,
        web['caminho'] as String? ?? '/',
        (v) => _caminhoPainelSalvo = v,
      );
      if (mudou && !_editarPainelWeb) _preencherPainelWeb();
    }
    var mudouBaiacuWeb = false;
    if (estado['cliente_web'] case final Map<String, dynamic> baiacu) {
      final antes = mudou;
      mudou = false;
      definir(
        _baiacuWebAtivo,
        baiacu['ativo'] == true,
        (v) => _baiacuWebAtivo = v,
      );
      definir(
        _limiteWebSalvo,
        baiacu['limite'] as int? ?? 20,
        (v) => _limiteWebSalvo = v,
      );
      definir(
        _caminhoWebSalvo,
        baiacu['caminho'] as String? ?? '/baiacu/',
        (v) => _caminhoWebSalvo = v,
      );
      mudouBaiacuWeb = mudou;
      mudou = antes || mudou;
    }
    if (mudouBaiacuWeb && !_editarBaiacuWeb) _preencherBaiacuWeb();
    definir(
      _baiacuWebInstalado,
      estado['baiacu_web_instalado'] == true,
      (v) => _baiacuWebInstalado = v,
    );
    final escuta = estado['painel_web_escuta'];
    definir(_escutaWeb, switch (escuta) {
      {'erro': final String erro} => erro,
      {'endereco': final String endereco, 'alcance': final String alcance} =>
        'Escutando em $endereco ($alcance).',
      _ => '',
    }, (v) => _escutaWeb = v);
    definir(
      _escutaWebFalhou,
      escuta is Map && escuta['erro'] is String,
      (v) => _escutaWebFalhou = v,
    );
    _pastaPadrao = estado['pasta_padrao'] as String?;
    _pastaPadraoLivre = estado['pasta_padrao_livre'] != false;
    definir(_versao, estado['versao'] as String? ?? '', (v) => _versao = v);
    // Linux (Docker): a última procura de versão nova, feita pelo próprio servidor.
    if (!_servidorWindows && estado.containsKey('atualizacao')) {
      final atualizacao = estado['atualizacao'];
      final nova = atualizacao is Map
          ? Map<String, dynamic>.from(atualizacao)
          : null;
      definir('$_atualizacao', '$nova', (_) => _atualizacao = nova);
    }
    _logs = estado['logs'] as String?;
    _logsPainel = estado['logs_painel'] as String?;
    // A trilha da tela do painel segue o nível do log (só grava em "Debug + trilha da tela").
    if (estado['nivel_log'] case final String nivel) {
      Trilha.gravando = nivel == 'debug_trilha';
      Diagnostico.seguirNivel(nivel);
    }
    definir(
      _databaseOk,
      estado['database_ok'] != false,
      (v) => _databaseOk = v,
    );
    final logado = estado['logado'];
    final usuario = logado is Map ? Map<String, dynamic>.from(logado) : null;
    if ('$usuario' != '$_usuario') {
      final saiu = _usuario != null && usuario == null;
      _usuario = usuario;
      mudou = true;
      // Quem está no painel e é de nível 4 já vem preenchido nas confirmações.
      if (usuario != null &&
          (usuario['nivel'] as num?)?.toInt() == 4 &&
          _ultimoLogin.isEmpty) {
        _ultimoLogin = usuario['login'] as String? ?? '';
      }
      // Outro database ou backup restaurado: as janelas abertas eram do login anterior.
      if (saiu) _depoisDeSair();
    }
    if (_emExecucao) {
      definir(_aprovar, estado['aprovar'] == true, (v) => _aprovar = v);
      final lista = [
        for (final pc in (estado['computadores'] as List? ?? const []))
          DispositivoServidor.deJson(pc as Map<String, dynamic>),
      ];
      if (!_mesmos(lista, _computadores)) {
        _computadores = lista;
        mudou = true;
      }
      final seq = estado['seq'] as int? ?? 0;
      if (seq < _seq) {
        // O serviço reiniciou: a lista recomeça na próxima consulta.
        _operacoes.clear();
        _seq = 0;
        mudou = true;
      } else {
        final novas = [
          for (final op in (estado['operacoes'] as List? ?? const []))
            OperacaoServidor.deJson(op as Map<String, dynamic>),
        ];
        if (novas.isNotEmpty) {
          _operacoes.insertAll(0, novas.reversed);
          if (_operacoes.length > _limiteOperacoes) {
            _operacoes.removeRange(_limiteOperacoes, _operacoes.length);
          }
          mudou = true;
        }
        _seq = seq;
      }
      if (_codigo == null &&
          _configurado &&
          _usuario != null &&
          _janelaConfiguracao != null) {
        unawaited(_carregarCodigo());
      }
      if (estado['regras'] case final Map regras when '$regras' != '$_regras') {
        _usarRegras(Map<String, dynamic>.from(regras));
        mudou = true;
      }
    } else if (_computadores.isNotEmpty) {
      _computadores = [];
      mudou = true;
    }
    if (_campoPorta.text.isEmpty) _campoPorta.text = '$_porta';
    if (mudou) _redesenhar();
  }

  static bool _mesmos(
    List<DispositivoServidor> a,
    List<DispositivoServidor> b,
  ) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }

  // ------------------------------------------------------------------------------------------
  // Ações
  // ------------------------------------------------------------------------------------------

  // ------------------------------------------------------------------------------------------
  // Login e confirmação de nível 4
  // ------------------------------------------------------------------------------------------

  /// Com database configurado, o painel abre na tela de login. Até a primeira resposta do
  /// serviço, também: o painel não aparece por um instante antes do login.
  ///
  /// No navegador, sem conexão com o servidor (abrindo ou reconectando), também: a tela não
  /// mostra o painel com dados antigos de antes da queda.
  bool get _naTelaDeLogin =>
      (_usuario == null || _comemorando) &&
      ((kIsWeb && _ponte == null) ||
          ((_configurado || _servico == '') &&
              _ponte != null &&
              _falhaPonte == null &&
              _ponte?.semPermissao == null));

  /// Login certo: o baiacu comemora na tela de login antes de o painel abrir.
  bool _comemorando = false;

  /// Confere o login no serviço. Certo, devolve o que abre o painel (chamado pela tela de
  /// login depois da animação); errado, mostra a mensagem e devolve null.
  Future<VoidCallback?> _entrarNoPainel(String login, String senha) async {
    final ponte = _ponte;
    if (ponte == null || _entrando) return null;
    setState(() {
      _entrando = true;
      _mensagemLogin = '';
    });
    try {
      final usuario = await ponte.pedir<Map<String, dynamic>>('entrar', {
        'login': login.trim(),
        'senha': senha,
      });
      if (!mounted || usuario == null) return null;
      Diagnostico.registrar('servidor', 'painel', 'entrou');
      setState(() {
        _comemorando = true;
        _avisoLogin = null;
        _usuario = usuario;
        if ((usuario['nivel'] as num?)?.toInt() == 4) {
          _ultimoLogin = usuario['login'] as String? ?? _ultimoLogin;
        }
      });
      unawaited(_consultar());
      Timer? garantia;
      void abrir() {
        garantia?.cancel();
        garantia = null;
        if (mounted && _comemorando) setState(() => _comemorando = false);
      }

      // Garantia: o painel abre mesmo se a tela de login sumir no meio da animação.
      garantia = Timer(const Duration(seconds: 3), abrir);
      return abrir;
    } on ErroPainel catch (erro) {
      if (mounted) setState(() => _mensagemLogin = erro.mensagem);
      return null;
    } finally {
      if (mounted) setState(() => _entrando = false);
    }
  }

  /// Redefinição do master pela senha mestra, feita pelo serviço.
  Future<void> _redefinirMaster({
    required String senhaMestra,
    required String novaSenha,
    required String novoLogin,
    required String novoNome,
  }) async {
    final ponte = _ponte;
    if (ponte == null)
      throw const ErroPainel('O serviço do servidor não está disponível.');
    final usuario = await ponte
        .pedir<Map<String, dynamic>>('redefinir_master', {
          'senha_mestra': senhaMestra,
          'nova_senha': novaSenha,
          'novo_login': novoLogin,
          'novo_nome': novoNome,
        });
    if (!mounted) return;
    setState(() {
      _mensagemLogin = '';
      _ultimoLogin = usuario?['login'] as String? ?? _ultimoLogin;
      _avisoLogin = (
        texto: 'Conta MASTER redefinida. Entre com a senha nova.',
        feito: true,
      );
    });
  }

  Future<void> _sair() async {
    final ponte = _ponte;
    if (ponte == null || _ocupado != null) return;
    try {
      await ponte.pedir<Object?>('sair');
    } on ErroPainel {
      // A ponte encerrada também tira o usuário do painel.
    }
    if (!mounted) return;
    _usuario = null;
    _depoisDeSair();
    _redesenhar();
  }

  /// Fecha o que era do usuário que saiu: janelas, confirmação e dados do servidor.
  void _depoisDeSair() {
    _autorizacao = null;
    _codigo = null;
    _ocultarCodigo();
    _computadores = [];
    _operacoes.clear();
    _seq = 0;
    _mensagemLogin = '';
    _fecharJanelasDaSessao();
  }

  /// Código da confirmação de nível 4. Pede a senha quando não há confirmação válida e
  /// devolve null se a pessoa cancelar.
  Future<String?> _confirmarNivel4() async {
    final atual = _autorizacao;
    if (atual != null && DateTime.now().isBefore(_autorizacaoAte)) return atual;
    final resposta = await _comNivel4(
      titulo: 'Confirmar alteração',
      explicacao:
          'Alterações no servidor pedem a senha de um usuário de nível 4. A confirmação vale por 5 minutos neste painel.',
      botao: 'Confirmar',
      icone: Icons.verified_user_outlined,
      andamento: 'Conferindo…',
      acao: 'autorizar',
    );
    final codigo = resposta?['autorizacao'] as String?;
    if (codigo == null) return null;
    final validade = (resposta!['validade'] as num? ?? 300).toInt();
    _autorizacao = codigo;
    // Uma folga para a alteração não chegar ao serviço com a confirmação vencendo.
    _autorizacaoAte = DateTime.now().add(Duration(seconds: validade - 15));
    return codigo;
  }

  /// Alteração importante: pede a confirmação de nível 4 (que vale alguns minutos) e executa.
  Future<T?> _alterar<T>(
    String texto,
    String acao, [
    Map<String, Object?> dados = const {},
    void Function(Map<String, dynamic>)? progresso,
  ]) async {
    if (_ocupado != null) return null;
    final autorizacao = await _confirmarNivel4();
    if (autorizacao == null) return null;
    var vencida = false;
    final resposta = await _executar<T>(
      texto,
      acao,
      {...dados, 'autorizacao': autorizacao},
      progresso,
      () => vencida = true,
    );
    if (!vencida) return resposta;
    // O serviço reiniciou (salvar a aba WEB, a porta…) e esqueceu a confirmação, ou o prazo
    // acabou: o pedido foi recusado antes de gravar nada, então pede a senha de novo e repete.
    final nova = await _confirmarNivel4();
    if (nova == null) return null;
    return _executar<T>(texto, acao, {...dados, 'autorizacao': nova}, progresso);
  }

  /// Escolher ou criar o database: sem database que abra, não há quem confirme (é o caminho
  /// para recuperar o servidor); com ele, é uma alteração como as outras.
  bool get _databaseExigeConfirmacao =>
      _configurado && _databaseOk && _usuario != null;

  /// Recria o serviço do servidor no Windows (o painel já roda como administrador) e o inicia.
  void _instalarServico() =>
      _executar<Object?>('Instalando o serviço…', 'instalar_servico');

  /// Executa uma ação da ponte mostrando o que acontece e avisando se der errado.
  Future<T?> _executar<T>(
    String texto,
    String acao, [
    Map<String, Object?> dados = const {},
    void Function(Map<String, dynamic>)? progresso,
    void Function()? aoVencerConfirmacao,
  ]) async {
    final ponte = _ponte;
    if (ponte == null || _ocupado != null) return null;
    _ocupado = texto;
    _redesenhar();
    try {
      final resposta = await ponte.pedir<T>(acao, dados, progresso);
      unawaited(_consultar());
      return resposta;
    } on ErroPainel catch (erro) {
      if (erro.tipo == 'Nivel4') {
        _autorizacao = null;
        if (aoVencerConfirmacao != null) {
          Diagnostico.registrar('servidor', acao, 'confirmacao_vencida_pede_de_novo');
          aoVencerConfirmacao();
          return null;
        }
      }
      if (erro.tipo == 'Login') {
        _usuario = null;
        _depoisDeSair();
        return null;
      }
      await _mensagem(erro.mensagem);
      return null;
    } finally {
      _ocupado = null;
      _redesenhar();
    }
  }

  Future<void> _mensagem(
    String texto, {
    String titulo = 'Baiacu NFS-e Server',
  }) => _janela(
    Dialogo(
      idLayout: 'Janela.painel_servidor.aviso',
      largura: 460,
      titulo: (_) => textoTitulo(titulo),
      conteudo: (_) => Tx(texto, idLayout: 'Texto.painel_servidor.aviso'),
      acoes: (janela) => [
        Botao(
          'OK',
          idLayout: 'Botao.painel_servidor.fecharAviso',
          aoClicar: () => Navigator.of(janela).pop(),
        ),
      ],
    ),
  );

  Future<bool> _confirmar(String texto, String botao) async {
    var aceitou = false;
    await _janela(
      Dialogo(
        idLayout: 'Janela.painel_servidor.confirmar',
        largura: 460,
        titulo: (_) => textoTitulo('Baiacu NFS-e Server'),
        conteudo: (_) => Tx(texto, idLayout: 'Texto.painel_servidor.confirmar'),
        acoes: (janela) => [
          Botao.texto(
            'Cancelar',
            idLayout: 'Botao.painel_servidor.cancelarConfirmacao',
            aoClicar: () => Navigator.of(janela).pop(),
          ),
          Botao(
            botao,
            idLayout: 'Botao.painel_servidor.confirmar',
            aoClicar: () {
              aceitou = true;
              Navigator.of(janela).pop();
            },
          ),
        ],
      ),
    );
    return aceitou;
  }

  Future<void> _janela(Dialogo dialogo, {bool fixa = false}) async {
    if (!mounted) return;
    dialogo.aberto = true;
    try {
      await showDialog<void>(
        context: context,
        barrierDismissible: !fixa,
        // A janela fixa (a senha mestra recém-gerada) sobrevive ao fim da sessão: o servidor
        // reinicia logo depois de mostrá-la, e ela só fecha quando a pessoa confirmar.
        routeSettings: fixa ? const RouteSettings(name: _rotaFixa) : null,
        builder: (_) => PopScope(
          canPop: !fixa,
          child: Dialog(
            backgroundColor: Colors.transparent,
            child: CartaoDialogo(dialogo),
          ),
        ),
      );
    } finally {
      dialogo.descartar();
      if (fixa && _fecharDepoisDaFixa) {
        _fecharDepoisDaFixa = false;
        if (mounted && _usuario == null) {
          Navigator.of(context).popUntil((rota) => rota.isFirst);
        }
      }
    }
  }

  static const _rotaFixa = 'painel_servidor.janela_fixa';

  /// A sessão acabou com uma janela fixa aberta: as de baixo fecham quando ela fechar.
  bool _fecharDepoisDaFixa = false;

  /// Fecha as janelas do login que acabou, menos uma janela fixa (e o que está embaixo dela).
  void _fecharJanelasDaSessao() {
    if (!mounted) return;
    var parouNaFixa = false;
    Navigator.of(context).popUntil((rota) {
      if (rota.settings.name == _rotaFixa) parouNaFixa = true;
      return rota.isFirst || rota.settings.name == _rotaFixa;
    });
    if (parouNaFixa) _fecharDepoisDaFixa = true;
  }

  Future<void> _abrirLogs(String? pasta) async {
    if (pasta == null) return;
    if (kIsWeb) {
      final autorizacao = await _confirmarNivel4();
      if (autorizacao == null) return;
      final resultado = await _executar<Map<String, dynamic>>(
        'Preparando o log…',
        'baixar_log',
        {'painel': pasta == _logsPainel, 'autorizacao': autorizacao},
      );
      if (resultado?['baixar'] case final String url) baixarArquivo(url);
      return;
    }
    try {
      final logs = Directory(pasta);
      if (!await logs.exists()) {
        await _mensagem('A pasta de logs ainda não foi criada.');
        return;
      }
      await Process.start('explorer.exe', [logs.path]);
    } on Exception {
      await _mensagem('Não foi possível abrir a pasta de logs.');
    }
  }

  Future<void> _carregarCodigo() async {
    final ponte = _ponte;
    if (ponte == null || !_emExecucao) return;
    try {
      final resposta = await ponte.pedir<Map<String, dynamic>>('codigo');
      if (resposta?['codigo'] case final String codigo) {
        _codigo = codigo;
        if (_codigoVisivel) _mascaraCodigo.text = codigo;
        _redesenhar();
      }
    } on ErroPainel {
      // O código aparece quando o serviço responder.
    }
  }

  void _alternarCodigo() {
    final codigo = _codigo;
    if (codigo == null) return;
    _codigoVisivel = !_codigoVisivel;
    _mascaraCodigo.text = _codigoVisivel ? codigo : _codigoOculto;
    _redesenhar();
  }

  void _ocultarCodigo() {
    _codigoVisivel = false;
    _mascaraCodigo.text = _codigoOculto;
  }

  Future<void> _gerarCodigo() async {
    if (!await _confirmar(
      'O código atual deixa de funcionar. Cada computador cliente vai precisar do novo código para conectar.',
      'Gerar novo código',
    )) {
      return;
    }
    final resposta = await _alterar<Map<String, dynamic>>(
      'Gerando o código…',
      'gerar_codigo',
    );
    if (resposta?['codigo'] case final String codigo) {
      _codigo = codigo;
      _codigoCopiado.limpar();
      if (_codigoVisivel) _mascaraCodigo.text = codigo;
      _redesenhar();
    }
  }

  Future<void> _copiarCodigo() async {
    final codigo = _codigo;
    if (codigo == null) return;
    try {
      await Clipboard.setData(ClipboardData(text: codigo));
      if (mounted && _codigo == codigo) _codigoCopiado.marcar();
    } on PlatformException {
      await _mensagem('Não foi possível copiar o código de acesso.');
    }
  }

  Future<String?> _pastaNoServidor({String? inicial}) async {
    if (!kIsWeb) return escolherPasta(pastaInicial: inicial);
    final dialogo = Dialogo(
      idLayout: 'Janela.painel_servidor.pastaNoServidor',
      largura: TamanhosPainelServidor.configuracao.largura,
      titulo: (_) => textoTitulo('Pasta no servidor'),
      conteudo: (_) => const SizedBox.shrink(),
    );
    final pasta = dialogo.texto(inicial ?? '');
    String? escolhida;
    void confirmar(BuildContext janela) {
      final caminho = pasta.text.trim();
      if (caminho.isEmpty) return;
      escolhida = caminho;
      Navigator.of(janela).pop();
    }

    dialogo.conteudo = (janela) => CampoTexto(
      idLayout: 'Campo.painel_servidor.pastaNoServidor',
      rotulo: 'Caminho da pasta no servidor',
      controle: pasta,
      aoEnviar: (_) => confirmar(janela),
    );
    dialogo.acoes = (janela) => [
      Botao.texto(
        'Cancelar',
        idLayout: 'Botao.painel_servidor.cancelarPasta',
        aoClicar: () => Navigator.of(janela).pop(),
      ),
      Botao(
        'Selecionar',
        idLayout: 'Botao.painel_servidor.confirmarPasta',
        aoClicar: () => confirmar(janela),
      ),
    ];
    await _janela(dialogo);
    return escolhida;
  }

  Future<void> _selecionarDatabase() async {
    final String? escolhida;
    try {
      escolhida = await _pastaNoServidor(
        inicial: _database ?? (kIsWeb ? _pastaPadrao : null),
      );
    } on Exception {
      await _mensagem('Não foi possível abrir o seletor de pastas.');
      return;
    }
    if (escolhida == null || !mounted) return;
    final resposta = _databaseExigeConfirmacao
        ? await _alterar<Map<String, dynamic>>(
            'Trocando o database…',
            'selecionar_database',
            {'pasta': escolhida},
          )
        : await _executar<Map<String, dynamic>>(
            'Trocando o database…',
            'selecionar_database',
            {'pasta': escolhida, if (kIsWeb) 'instalacao': codigoInstalacao},
          );
    if (resposta != null) {
      _codigo = null;
      await _consultar();
      _fecharJanelas();
    }
  }

  /// Depois de escolher ou criar o database o serviço reinicia com ele: as janelas abertas
  /// (Configurações do servidor) eram do database anterior e fecham sozinhas.
  void _fecharJanelas() {
    if (mounted) Navigator.of(context).popUntil((rota) => rota.isFirst);
  }

  Future<void> _criarDatabase() async {
    // Trocar um database que funciona por um novo pede a confirmação de nível 4 antes.
    String? autorizacao;
    if (_databaseExigeConfirmacao) {
      autorizacao = await _confirmarNivel4();
      if (autorizacao == null) return;
    }
    final dialogo = Dialogo(
      idLayout: 'Janela.painel_servidor.criarDatabase',
      largura: TamanhosPainelServidor.criarDatabase.largura,
      marcador: 'criar_database',
      titulo: (_) => textoTitulo('Criar novo database'),
      conteudo: (_) => const SizedBox.shrink(),
    );
    final nome = dialogo.texto();
    final login = dialogo.texto();
    final senha = dialogo.texto();
    final confirma = dialogo.texto();
    final codigo = dialogo.texto();
    String erro = '';
    var criando = false;
    // Com a pasta padrão já ocupada por um database, o novo vai para a pasta que o usuário
    // escolher; o que estava em uso continua onde está.
    String? pasta;
    final padraoLivre = _pastaPadraoLivre;
    final pastaDatabase = kIsWeb && !_servidorWindows
        ? '/database'
        : '\\database';
    String? destino() {
      final escolhida = pasta;
      if (escolhida == null) {
        if (!padraoLivre) return null;
        final padrao = _pastaPadrao;
        return padrao == null
            ? 'Pasta de dados do servidor'
            : '$padrao$pastaDatabase';
      }
      // Escolhida a própria pasta database, ela é usada; senão, a database vai dentro dela.
      return escolhida.toLowerCase().endsWith(pastaDatabase)
          ? escolhida
          : '$escolhida$pastaDatabase';
    }

    Future<void> escolher() async {
      final String? escolhida;
      try {
        escolhida = await _pastaNoServidor(
          inicial: pasta ?? (kIsWeb ? _pastaPadrao : null),
        );
      } on Exception {
        erro = 'Não foi possível abrir o seletor de pastas.';
        dialogo.atualizar();
        return;
      }
      if (escolhida == null) return;
      pasta = escolhida;
      erro = '';
      dialogo.atualizar();
    }

    Future<void> criar(BuildContext janela) async {
      if (criando) return;
      if (destino() == null) {
        erro = 'Escolha a pasta do database novo.';
        dialogo.atualizar();
        return;
      }
      if (mascaraCodigo(codigo.text).length != tamanhoCodigo) {
        erro = 'Informe o código de autorização: 2 letras ou números.';
        dialogo.atualizar();
        return;
      }
      criando = true;
      erro = '';
      dialogo.atualizar();
      final ponte = _ponte;
      try {
        if (ponte == null)
          throw const ErroPainel('O serviço do servidor não está disponível.');
        final resposta = await ponte
            .pedir<Map<String, dynamic>>('criar_database', {
              'nome': nome.text,
              'login': login.text,
              'senha': senha.text,
              'confirma': confirma.text,
              'codigo': mascaraCodigo(codigo.text),
              'pasta': ?pasta,
              'autorizacao': ?autorizacao,
              if (kIsWeb) 'instalacao': codigoInstalacao,
            });
        if (!janela.mounted) return;
        Navigator.of(janela).pop();
        final senhaMestra = resposta?['senha_mestra'] as String?;
        if (senhaMestra != null) await _mostrarSenhaMestra(senhaMestra);
        if (resposta?['aviso'] case final String aviso) await _mensagem(aviso);
        await _consultar();
        _fecharJanelas();
      } on ErroPainel catch (e) {
        erro = e.mensagem;
      } finally {
        criando = false;
        dialogo.atualizar();
      }
    }

    Widget campo(
      BuildContext janela,
      String id,
      String rotulo,
      TextEditingController controle, {
      bool segredo = false,
      bool primeiro = false,
      int? maximo,
      String Function(String)? mascara,
      String? dica,
    }) => CampoTexto(
      idLayout: 'Campo.painel_servidor.criarDatabase.$id',
      rotulo: rotulo,
      controle: controle,
      largura: TamanhosPainelServidor.campoCriarDatabase.largura,
      altura: TamanhosPainelServidor.campoCriarDatabase.altura,
      senha: segredo,
      revelarSenha: segredo,
      focoInicial: primeiro,
      maximo: maximo,
      // Sem contador: os campos ficam com a mesma distância entre si.
      ocultarContador: true,
      mascara: mascara,
      dicaMouse: dica,
      desabilitado: criando,
      // Enter em qualquer campo cria o database (o que faltar aparece na mensagem).
      aoEnviar: (_) => criar(janela),
    );
    dialogo.conteudo = (janela) => col(
      [
        const Tx(
          'O database novo começa vazio. Crie aqui a conta MASTER, que tem acesso a tudo; depois é só entrar com ela pelo Baiacu no modo cliente, neste ou em outro computador.',
          idLayout: 'Texto.painel_servidor.criarDatabase.explicacao',
        ),
        if (_configurado)
          const Tx(
            'O database em uso continua na pasta dele: para voltar a ele, use Selecionar outro database.',
            tam: Letra.apoio,
            idLayout: 'Texto.painel_servidor.criarDatabase.atual',
          ),
        _pastaDoDatabaseNovo(destino(), padraoLivre, criando, escolher),
        campo(
          janela,
          'nome',
          'Seu nome',
          nome,
          primeiro: true,
          maximo: nomeMax,
          mascara: (s) => s.toUpperCase(),
        ),
        campo(
          janela,
          'login',
          'Usuário',
          login,
          maximo: loginMax,
          mascara: mascaraLogin,
          dica: 'Só letras, sem acentos.',
        ),
        campo(janela, 'senha', 'Senha', senha, segredo: true),
        campo(janela, 'confirma', 'Confirmar senha', confirma, segredo: true),
        // O código é metade de uma autorização (código + senha): fica fora do log.
        ForaDaTrilha(
          resumo: 'Código de autorização: oculto',
          child: campo(
            janela,
            'codigo',
            'Código de autorização',
            codigo,
            maximo: tamanhoCodigo,
            mascara: mascaraCodigo,
            dica: '2 letras ou números, escolhidos por você.',
          ),
        ),
        const Tx(
          explicacaoCodigo,
          tam: Letra.apoio,
          idLayout: 'Texto.painel_servidor.criarDatabase.explicacaoCodigo',
        ),
        if (erro.isNotEmpty)
          Tx(
            erro,
            cor: Theme.of(context).colorScheme.error,
            idLayout: 'Texto.painel_servidor.criarDatabase.erro',
          ),
      ],
      justa: true,
      idLayout: 'Grupo.painel_servidor.col.criarDatabase',
    );
    dialogo.acoes = (janela) => [
      Botao.texto(
        'Cancelar',
        idLayout: 'Botao.painel_servidor.criarDatabase.cancelar',
        desabilitado: criando,
        aoClicar: () => Navigator.of(janela).pop(),
      ),
      Botao(
        criando ? 'Criando…' : 'Criar database',
        icone: Icones.incluir,
        idLayout: 'Botao.painel_servidor.criarDatabase.criar',
        desabilitado: criando,
        aoClicar: () => criar(janela),
      ),
    ];
    await _janela(dialogo);
  }

  /// Onde o database novo vai ficar, com o botão para escolher outra pasta. Sem [destino], a
  /// pasta padrão já tem um database e a escolha é obrigatória.
  Widget _pastaDoDatabaseNovo(
    String? destino,
    bool padraoLivre,
    bool criando,
    Future<void> Function() escolher,
  ) {
    final cores = Theme.of(context).colorScheme;
    return col(
      [
        Tx(
          'Pasta do database novo',
          tam: Letra.apoio,
          peso: FontWeight.w600,
          idLayout: 'Texto.painel_servidor.criarDatabase.pastaTitulo',
        ),
        lin(
          [
            Expanded(
              child: destino == null
                  ? Tx(
                      'Já existe um database na pasta padrão do servidor. Escolha a pasta do database novo.',
                      tam: Letra.apoio,
                      cor: cores.error,
                      idLayout: 'Texto.painel_servidor.criarDatabase.semPasta',
                    )
                  : Tx(
                      destino,
                      // Caminho em fonte de código; a frase do padrão, no texto comum.
                      fonte: destino.contains('\\') ? 'Consolas' : null,
                      tam: destino.contains('\\') ? Letra.codigo : null,
                      selecionavel: true,
                      idLayout: 'Texto.painel_servidor.criarDatabase.pasta',
                    ),
            ),
            Botao.contorno(
              'Escolher pasta',
              icone: Icons.folder_open_outlined,
              idLayout: 'Botao.painel_servidor.criarDatabase.escolherPasta',
              desabilitado: criando,
              aoClicar: escolher,
            ),
          ],
          espaco: Medida.espacoEntreCampos,
          idLayout: 'Grupo.painel_servidor.lin.criarDatabase.pasta',
        ),
      ],
      espaco: 6,
      justa: true,
      idLayout: 'Grupo.painel_servidor.col.criarDatabase.pasta',
    );
  }

  /// A senha mestra recém-gerada, no mesmo desenho do Baiacu (primeiro acesso e troca da
  /// senha mestra): campo de leitura com o botão de copiar, o aviso em vermelho e o que ela abre.
  Future<void> _mostrarSenhaMestra(
    String senhaMestra, {
    String titulo = 'Database criado',
    String instrucao =
        'O database do servidor é criptografado por inteiro: cadastros, usuários e senhas só abrem com a senha de um usuário ou com a senha mestra abaixo.',
    String? proximo =
        'Para começar, abra o Baiacu no modo cliente, cole o código de acesso do servidor no perfil de conexão e entre com a conta MASTER.',
  }) async {
    final copiada = MarcaCopiado();
    final dialogo = Dialogo(
      idLayout: 'Janela.painel_servidor.senhaMestra',
      largura: TamanhosPainelServidor.senhaMestra.largura,
      marcador: '_modal_obrigatorio_',
      titulo: (_) => textoTitulo(titulo),
      conteudo: (_) => const SizedBox.shrink(),
    );
    final campo = dialogo.texto(senhaMestra);
    dialogo.conteudo = (contexto) => col(
      [
        Tx(
          instrucao,
          cor: Colors.grey[800],
          idLayout: 'Texto.painel_servidor.senhaMestra.instrucao',
        ),
        lin(
          [
            Expanded(
              // A senha mestra nunca vai para o log (trilha da tela).
              child: ForaDaTrilha(
                resumo: 'Senha mestra de recuperação: oculta',
                child: CampoTexto(
                  controle: campo,
                  rotulo: 'Senha mestra de recuperação',
                  somenteLeitura: true,
                  expandir: true,
                  alinhamento: TextAlign.center,
                  estilo: const TextStyle(
                    fontSize: Letra.senhaMestra,
                    fontWeight: FontWeight.bold,
                    fontFamily: 'Consolas',
                  ),
                  idLayout: 'Campo.painel_servidor.senhaMestra.valor',
                ),
              ),
            ),
            ValueListenableBuilder<bool>(
              valueListenable: copiada,
              builder: (_, ok, _) => BotaoIcone(
                ok ? Icons.check : Icons.content_copy,
                dica: ok ? 'Copiada' : 'Copiar',
                idLayout: 'Botao.painel_servidor.senhaMestra.copiar',
                aoClicar: () async {
                  try {
                    await Clipboard.setData(ClipboardData(text: senhaMestra));
                    copiada.marcar();
                  } on PlatformException {
                    await _mensagem(
                      'Não foi possível copiar. Selecione o texto no campo e use Ctrl+C.',
                    );
                  }
                },
              ),
            ),
          ],
          espaco: 4,
          idLayout: 'Grupo.painel_servidor.lin.senhaMestra',
        ),
        Tx(
          'Anote e guarde FORA do computador (papel). Ela NÃO será mostrada novamente.',
          peso: FontWeight.bold,
          cor: Colors.red[700],
          idLayout: 'Texto.painel_servidor.senhaMestra.aviso',
        ),
        Tx(
          textoSenhaMestra,
          tam: Letra.apoio,
          cor: Colors.grey[700],
          idLayout: 'Texto.painel_servidor.senhaMestra.explicacao',
        ),
        if (proximo != null)
          Tx(
            proximo,
            tam: Letra.apoio,
            cor: Colors.grey[700],
            idLayout: 'Texto.painel_servidor.senhaMestra.proximo',
          ),
      ],
      justa: true,
      espaco: 12,
      cruzado: CrossAxisAlignment.stretch,
      idLayout: 'Grupo.painel_servidor.col.senhaMestra',
    );
    dialogo.acoes = (janela) => [
      Botao(
        'Anotei a senha mestra',
        icone: Icones.confirmar,
        idLayout: 'Botao.painel_servidor.senhaMestra.concluir',
        aoClicar: () => Navigator.of(janela).pop(),
      ),
    ];
    await _janela(dialogo, fixa: true);
    copiada.dispose();
  }

  Future<void> _salvarPorta() async {
    final porta = int.tryParse(_campoPorta.text.trim());
    if (porta == null || porta < 1 || porta > 65535) {
      await _mensagem('Informe uma porta entre 1 e 65535.');
      return;
    }
    if (porta == _porta) return;
    if (!await _confirmar(
      'O serviço reinicia para usar a porta $porta. Os computadores conectados são desconectados e precisam conectar de novo, com a porta nova no perfil de conexão.',
      'Trocar porta',
    )) {
      return;
    }
    await _alterar<Object?>('Trocando a porta…', 'porta', {'porta': porta});
  }

  Future<void> _procurarAtualizacao() async {
    final resposta = await _executar<Map<String, dynamic>>(
      'Procurando atualização…',
      'verificar_atualizacao',
    );
    if (resposta != null) {
      _atualizacao = resposta;
      _redesenhar();
    }
  }

  Future<void> _copiarComandosAtualizacao(Map<String, dynamic> a) async {
    final comandos = [for (final c in a['comandos'] as List) '$c'];
    await Clipboard.setData(ClipboardData(text: comandos.join('\n')));
  }

  Future<void> _atualizar() async {
    final versao = _atualizacao?['versao'] as String?;
    if (versao == null) return;
    if (!await _confirmar(
      'O Baiacu NFS-e Server será atualizado para a versão $versao. O painel fecha durante a atualização e os computadores conectados são desconectados: eles precisam conectar de novo quando o servidor voltar.',
      'Atualizar agora',
    )) {
      return;
    }
    await _alterar<Object?>('Atualizando…', 'atualizar', {'versao': versao}, (
      progresso,
    ) {
      _etapaAtualizacao = progresso['etapa'] as String?;
      _redesenhar();
    });
    _etapaAtualizacao = null;
    _redesenhar();
  }

  static String _intervalo(int minutos) => minutos < 60
      ? '$minutos minutos'
      : (minutos == 60 ? '1 hora' : '${minutos ~/ 60} horas');

  void _usarRegras(Map<String, dynamic> regras) {
    _regras = regras;
    _cofreAmbientes.por(regras['cofre_ambientes'] as String? ?? 'atual');
    _cofreAmbientes.avisar();
    _cofreIntervalo.opcoes = [
      for (final m in (regras['opcoes_intervalo'] as List? ?? const [60]))
        Opcao('$m', _intervalo((m as num).toInt())),
    ];
    _cofreIntervalo.por('${regras['cofre_intervalo'] ?? 60}');
    _cofreIntervalo.avisar();
    // Outro painel mudou as regras: o número que a pessoa está digitando fica.
    if (!_toleranciaEditada) _preencherTolerancia();
  }

  /// A tolerância gravada, em segundos.
  int get _toleranciaSalva => (_regras['tolerancia_queda'] as num?)?.toInt() ?? 90;
  int get _toleranciaMinima => (_regras['tolerancia_minima'] as num?)?.toInt() ?? 15;
  int get _toleranciaMaxima => (_regras['tolerancia_maxima'] as num?)?.toInt() ?? 600;
  bool get _toleranciaEmMinutos => _unidadeTolerancia.valor == 'min';

  /// Mostra a tolerância gravada na unidade que dá o número mais curto.
  void _preencherTolerancia() {
    final segundos = _toleranciaSalva;
    final minutos = toleranciaEmMinutos(segundos);
    _unidadeTolerancia.por(minutos ? 'min' : 's');
    _unidadeTolerancia.avisar();
    _campoTolerancia.text = textoDaTolerancia(segundos, emMinutos: minutos);
  }

  /// Os segundos que estão no campo, na unidade escolhida (`null` se não é um número).
  int? get _toleranciaDigitada =>
      segundosDaTolerancia(_campoTolerancia.text, emMinutos: _toleranciaEmMinutos);

  /// Digitar na tolerância acende ou apaga o Salvar tolerância (o mesmo tempo apaga).
  bool _toleranciaEditada = false;
  void _editarTolerancia([String? _]) {
    final editada = _toleranciaDigitada != _toleranciaSalva;
    if (editada == _toleranciaEditada) return;
    _toleranciaEditada = editada;
    _redesenhar();
  }

  /// Trocar a unidade converte o número no campo: o tempo continua o mesmo.
  void _trocarUnidadeTolerancia(String? unidade) {
    final emMinutos = unidade == 'min';
    final anterior = segundosDaTolerancia(_campoTolerancia.text, emMinutos: !emMinutos);
    if (anterior != null && anterior >= 0) {
      _campoTolerancia.text = textoDaTolerancia(anterior, emMinutos: emMinutos);
    }
    _editarTolerancia();
  }

  Future<void> _salvarTolerancia() async {
    final segundos = _toleranciaDigitada;
    final limites =
        'A tolerância a quedas vai de ${rotuloTolerancia(_toleranciaMinima)} a ${rotuloTolerancia(_toleranciaMaxima)}.';
    if (segundos == null) {
      await _mensagem(
        _toleranciaEmMinutos
            ? 'Informe os minutos com um número, como 2 ou 1,5. $limites'
            : 'Informe os segundos com um número inteiro, como 90. $limites',
      );
      return;
    }
    if (segundos < _toleranciaMinima || segundos > _toleranciaMaxima) {
      await _mensagem(limites);
      return;
    }
    if (segundos == _toleranciaSalva) return;
    _toleranciaEditada = false;
    await _definirRegras({'tolerancia_queda': segundos});
    // Gravada ou recusada, o campo mostra o que vale no servidor.
    _preencherTolerancia();
    _redesenhar();
  }

  /// Grava uma mudança das regras (vale na hora para todos os computadores).
  Future<void> _definirRegras(Map<String, Object?> mudanca) async {
    final novas = {..._regras, ...mudanca}
      ..remove('opcoes_intervalo')
      ..remove('tolerancia_minima')
      ..remove('tolerancia_maxima');
    final resposta = await _alterar<Map<String, dynamic>>(
      'Salvando…',
      'definir_regras',
      {'regras': novas},
    );
    if (resposta != null) _usarRegras(resposta);
    _redesenhar();
  }

  static String _rotuloMb(int mb) => mb >= 1000 ? '${mb ~/ 1000} GB' : '$mb MB';
  static String _rotuloDias(int d) => switch (d) {
    90 => '3 meses',
    180 => '6 meses',
    365 => '1 ano',
    730 => '2 anos',
    _ => '$d dias',
  };

  void _usarLogs(Map<String, dynamic> situacao) {
    _logsServico = situacao;
    _logsTamanho.opcoes = [
      for (final m in (situacao['opcoes_mb'] as List? ?? const [100]))
        Opcao('$m', _rotuloMb((m as num).toInt())),
    ];
    _logsTamanho.por('${situacao['max_mb'] ?? 100}');
    _logsTamanho.avisar();
    _logsPrazo.opcoes = [
      for (final d in (situacao['opcoes_dias'] as List? ?? const [90]))
        Opcao('$d', _rotuloDias((d as num).toInt())),
    ];
    _logsPrazo.por('${situacao['dias'] ?? 90}');
    _logsPrazo.avisar();
    final niveis = situacao['opcoes_nivel'] as List? ?? const [];
    _logsNivel.opcoes = niveis.isEmpty
        ? const [Opcao('normal', 'Normal')]
        : [for (final n in niveis) Opcao('${(n as List)[0]}', '${n[1]}')];
    _logsNivel.por('${situacao['nivel'] ?? 'normal'}');
    _logsNivel.avisar();
    Trilha.gravando = situacao['nivel'] == 'debug_trilha';
    Diagnostico.seguirNivel('${situacao['nivel'] ?? 'normal'}');
  }

  Future<void> _carregarLogs() async {
    final ponte = _ponte;
    if (ponte == null || !_emExecucao) return;
    try {
      final situacao = await ponte.pedir<Map<String, dynamic>>('logs');
      if (situacao != null && mounted) {
        _usarLogs(situacao);
        _redesenhar();
      }
    } on ErroPainel {
      // A aba mostra os logs quando o serviço responder.
    }
  }

  Future<void> _configurarLogs({
    int? maxMb,
    int? dias,
    bool? mascarar,
    String? nivel,
  }) async {
    final resposta =
        await _alterar<Map<String, dynamic>>('Salvando…', 'configurar_logs', {
          'max_mb': maxMb ?? (_logsServico['max_mb'] as num? ?? 100).toInt(),
          'dias': dias ?? (_logsServico['dias'] as num? ?? 90).toInt(),
          'mascarar': mascarar ?? _logsServico['mascarar'] != false,
          'nivel': nivel ?? _logsServico['nivel'] ?? 'normal',
        });
    if (resposta != null) _usarLogs(resposta);
    _redesenhar();
  }

  /// Janela das operações do database: pede um usuário de nível 4 (a senha dele libera a chave
  /// do banco só durante a operação), executa e devolve a resposta. O erro fica na janela.
  Future<Map<String, dynamic>?> _comNivel4({
    required String titulo,
    required String explicacao,
    required String botao,
    required IconData icone,
    required String andamento,
    required String acao,
    String? aviso,
    FutureOr<Map<String, Object?>> Function(String login, String senha)? dados,
    String? Function()? conferir,
    List<Widget> Function(Dialogo dialogo, bool ocupado)? extras,
    bool Function(ErroPainel erro)? aoRecusar,
  }) async {
    final dialogo = Dialogo(
      idLayout: 'Janela.painel_servidor.nivel4',
      largura: TamanhosPainelServidor.nivel4.largura,
      marcador: 'nivel4',
      titulo: (janela) => _tituloComX(janela, [textoTitulo(titulo)]),
      conteudo: (_) => const SizedBox.shrink(),
    );
    final login = dialogo.texto(_ultimoLogin);
    final senha = dialogo.texto();
    var erro = '';
    var ocupado = false;
    Map<String, dynamic>? resultado;
    Future<void> executar(BuildContext janela) async {
      if (ocupado) return;
      final problema =
          conferir?.call() ??
          (login.text.trim().isEmpty || senha.text.isEmpty
              ? 'Informe o usuário e a senha de nível 4.'
              : null);
      if (problema != null) {
        erro = problema;
        dialogo.atualizar();
        return;
      }
      final ponte = _ponte;
      if (ponte == null) {
        erro = 'O serviço do servidor não está disponível.';
        dialogo.atualizar();
        return;
      }
      ocupado = true;
      erro = '';
      _ocupado = andamento;
      _redesenhar();
      dialogo.atualizar();
      try {
        final usuario = login.text.trim();
        final credencial = senha.text;
        final parametros = await dados?.call(usuario, credencial);
        resultado = await ponte.pedir<Map<String, dynamic>>(acao, {
          ...?parametros,
          'login': usuario,
          'senha': credencial,
        });
        _ultimoLogin = login.text.trim();
        if (janela.mounted) Navigator.of(janela).pop();
      } on ErroPainel catch (e) {
        erro = e.mensagem;
        // `aoRecusar` devolve true quando a recusa não é da senha de nível 4 (ela já foi aceita
        // e continua no campo); nos outros casos a senha é apagada.
        if (aoRecusar?.call(e) != true) senha.clear();
      } on FalhaTransportePainel catch (e) {
        erro = e.mensagem;
      } finally {
        ocupado = false;
        _ocupado = null;
        _redesenhar();
        dialogo.atualizar();
        unawaited(_consultar());
      }
    }

    Widget campo(
      BuildContext janela,
      String id,
      String rotulo,
      TextEditingController controle, {
      bool segredo = false,
      bool primeiro = false,
      String Function(String)? mascara,
    }) => CampoTexto(
      idLayout: 'Campo.painel_servidor.nivel4.$id',
      rotulo: rotulo,
      controle: controle,
      largura: TamanhosPainelServidor.campoNivel4.largura,
      altura: TamanhosPainelServidor.campoNivel4.altura,
      senha: segredo,
      revelarSenha: segredo,
      focoInicial: primeiro,
      ocultarContador: true,
      mascara: mascara,
      desabilitado: ocupado,
      // Enter confirma, como o botão da janela.
      aoEnviar: (_) => executar(janela),
    );
    dialogo.conteudo = (contexto) => col(
      [
        Tx(explicacao, idLayout: 'Texto.painel_servidor.nivel4.explicacao'),
        ...?extras?.call(dialogo, ocupado),
        campo(
          contexto,
          'login',
          'Usuário de nível 4',
          login,
          primeiro: _ultimoLogin.isEmpty,
          mascara: mascaraLogin,
        ),
        campo(
          contexto,
          'senha',
          'Senha',
          senha,
          segredo: true,
          primeiro: _ultimoLogin.isNotEmpty,
        ),
        if (aviso != null)
          Tx(
            aviso,
            tam: Letra.apoio,
            cor: Colors.orange.shade800,
            idLayout: 'Texto.painel_servidor.nivel4.aviso',
          ),
        if (erro.isNotEmpty)
          Tx(
            erro,
            cor: Theme.of(contexto).colorScheme.error,
            idLayout: 'Texto.painel_servidor.nivel4.erro',
          ),
      ],
      justa: true,
      idLayout: 'Grupo.painel_servidor.col.nivel4',
    );
    dialogo.acoes = (janela) => [
      Botao.texto(
        'Cancelar',
        idLayout: 'Botao.painel_servidor.nivel4.cancelar',
        desabilitado: ocupado,
        aoClicar: () => Navigator.of(janela).pop(),
      ),
      Botao(
        ocupado ? andamento : botao,
        icone: icone,
        idLayout: 'Botao.painel_servidor.nivel4.executar',
        desabilitado: ocupado,
        aoClicar: () => executar(janela),
      ),
    ];
    await _janela(dialogo);
    return resultado;
  }

  Future<void> _conferirNotas() async {
    final r = await _comNivel4(
      titulo: 'Conferir o banco de notas',
      explicacao:
          'Confere se o banco de notas do Cofre está íntegro e refaz a cópia de segurança. Se houver problema, ele é recuperado da cópia. O servidor continua funcionando.',
      botao: 'Conferir',
      icone: Icons.verified_outlined,
      andamento: 'Conferindo…',
      acao: 'conferir_notas',
    );
    if (r?['mensagem'] case final String mensagem) await _mensagem(mensagem);
  }

  /// O que entra no backup (ou na restauração). Volta para "Dados e notas" a cada janela.
  final _partesBackup = Suspensa(
    opcoes: const [
      Opcao('tudo', 'Dados e notas'),
      Opcao('dados', 'Só os dados'),
      Opcao('notas', 'Só as notas'),
    ],
  );

  Suspensa _partes() => _partesBackup..por('tudo');

  static List<String> _listaPartes(String? escolha) => switch (escolha) {
    'dados' => const ['dados'],
    'notas' => const ['notas'],
    _ => const ['dados', 'notas'],
  };

  Widget _listaDePartes(Suspensa partes, bool ocupado, String id) =>
      ListaSuspensa(
        estado: partes,
        rotulo: 'O que entra',
        largura: TamanhosPainelServidor.campoNivel4.largura!,
        buscar: false,
        desabilitado: ocupado,
        idLayout: 'Lista.painel_servidor.$id.partes',
      );

  Future<void> _fazerBackup() async {
    final agora = DateTime.now();
    String dois(int n) => n.toString().padLeft(2, '0');
    String? destino;
    try {
      if (!kIsWeb)
        destino = await salvarArquivo(
          titulo: 'Salvar backup (.zip)',
          nome:
              'Baiacu-Server-backup-${agora.year}-${dois(agora.month)}-${dois(agora.day)}-${dois(agora.hour)}${dois(agora.minute)}.zip',
          extensoes: const ['zip'],
        );
    } on Exception {
      await _mensagem('Não foi possível abrir o seletor de arquivos.');
      return;
    }
    if ((!kIsWeb && destino == null) || !mounted) return;
    final partes = _partes();
    final r = await _comNivel4(
      titulo: 'Fazer backup',
      explicacao: kIsWeb
          ? 'O navegador baixa o backup quando o servidor termina de criá-lo.'
          : 'O backup é feito com o servidor funcionando e salvo em $destino.',
      botao: 'Fazer backup',
      icone: Icons.save_alt,
      andamento: 'Fazendo o backup…',
      acao: 'fazer_backup',
      extras: (_, ocupado) => [_listaDePartes(partes, ocupado, 'backup')],
      dados: (_, _) => {
        'partes': _listaPartes(partes.valor),
        'destino': destino,
      },
    );
    if (r?['baixar'] case final String url) {
      baixarArquivo(url);
    } else if (r?['arquivo'] case final String arquivo) {
      await _mensagem('Backup salvo em $arquivo.');
    }
  }

  Future<void> _restaurarBackup() async {
    final ArquivoPainel? arquivo;
    try {
      arquivo = await widget.escolherArquivoDeBackup();
    } on Exception {
      await _mensagem('Não foi possível abrir o seletor de arquivos.');
      return;
    }
    if (arquivo == null || !mounted) return;
    final backup = arquivo;
    final partes = _partes();
    TextEditingController? mestra;
    // A senha mestra do backup só serve para um backup de outro database (outra instalação, ou
    // anterior a uma troca de senha mestra): o deste database abre com a chave em uso. O campo
    // aparece quando o servidor a pede.
    var pedirMestra = false;
    final r = await _comNivel4(
      titulo: 'Restaurar backup',
      explicacao: 'Backup: ${arquivo.nome}',
      botao: 'Restaurar',
      icone: Icons.settings_backup_restore,
      andamento: 'Restaurando…',
      acao: 'restaurar_backup',
      aviso:
          'Os bancos do servidor são trocados pelos do backup. O serviço para por alguns segundos e os computadores conectados precisam entrar de novo.',
      extras: (dialogo, ocupado) {
        mestra ??= dialogo.texto();
        return [
          _listaDePartes(partes, ocupado, 'restaurar'),
          if (pedirMestra)
            CampoTexto(
              idLayout: 'Campo.painel_servidor.restaurar.senhaMestra',
              rotulo: 'Senha mestra do backup',
              controle: mestra!,
              largura: TamanhosPainelServidor.campoNivel4.largura,
              altura: TamanhosPainelServidor.campoNivel4.altura,
              senha: true,
              revelarSenha: true,
              focoInicial: true,
              ocultarContador: true,
              desabilitado: ocupado,
            ),
        ];
      },
      conferir: () => pedirMestra && (mestra?.text.trim() ?? '').isEmpty
          ? 'Informe a senha mestra do backup.'
          : null,
      aoRecusar: (erro) {
        if (erro.tipo != 'SenhaMestraNecessaria') return false;
        pedirMestra = true;
        return true;
      },
      dados: (login, senha) async {
        Object referencia = backup.arquivo;
        if (kIsWeb) referencia = await _fichaDoBackup(backup, login, senha);
        return {
          'arquivo': referencia,
          'senha_mestra': mestra?.text.trim() ?? '',
          'partes': _listaPartes(partes.valor),
        };
      },
    );
    if (r == null) return;
    _backupEnviado = null;
    final feitos = (r['restaurado'] as List? ?? const []).join(' e ');
    // Os usuários agora são os do backup: o painel volta ao login e o resultado fica nele.
    _avisoLogin = (
      texto:
          'Backup restaurado ($feitos). Entre de novo; os computadores também precisam entrar de novo no servidor.${r['aviso'] is String ? ' ${r['aviso']}' : ''}',
      feito: true,
    );
    _usuario = null;
    _depoisDeSair();
    _redesenhar();
  }

  /// A ficha do backup no servidor: a do envio anterior do mesmo arquivo, se ele continua lá
  /// inteiro (inclusive um envio que ainda está terminando), ou a de um envio novo.
  Future<String> _fichaDoBackup(
    ArquivoPainel backup,
    String login,
    String senha,
  ) async {
    final identidade = identidadeDoBackup(backup);
    final tamanho = tamanhoDoBackup(backup);
    final anterior = _backupEnviado;
    if (anterior != null && anterior.identidade == identidade) {
      try {
        final ficha = await anterior.ficha;
        if (await backupInteiroNoServidor('enviar/$ficha', tamanho)) {
          Diagnostico.registrar('servidor', 'painel', 'backup_ja_enviado');
          return ficha;
        }
      } on Object {
        // O envio anterior não terminou: vai de novo.
      }
    }
    final envio = (
      identidade: identidade,
      nome: backup.nome,
      ficha: _enviarBackup(backup, tamanho, login, senha),
    );
    _backupEnviado = envio;
    try {
      return await envio.ficha;
    } on Object {
      if (identical(_backupEnviado, envio)) _backupEnviado = null;
      rethrow;
    }
  }

  Future<String> _enviarBackup(
    ArquivoPainel backup,
    int tamanho,
    String login,
    String senha,
  ) async {
    final ficha = await _ponte?.pedir<Map<String, dynamic>>('preparar_envio', {
      'login': login,
      'senha': senha,
      'tamanho': tamanho,
    });
    if (ficha == null) {
      throw const ErroPainel('Não foi possível preparar o envio do backup.');
    }
    await enviarBackup(ficha['enviar'] as String, backup);
    return ficha['ficha'] as String;
  }

  Future<void> _trocarSenhaMestra() async {
    final r = await _comNivel4(
      titulo: 'Nova senha mestra',
      explicacao:
          'Gera uma senha mestra nova para o database do servidor. A anterior deixa de funcionar.',
      botao: 'Trocar senha mestra',
      icone: Icons.key,
      andamento: 'Trocando…',
      acao: 'trocar_senha_mestra',
      aviso:
          'O serviço para por alguns segundos e os computadores conectados precisam entrar de novo.',
    );
    if (r?['senha_mestra'] case final String nova) {
      await _mostrarSenhaMestra(
        nova,
        titulo: 'Senha mestra trocada',
        instrucao:
            'A senha mestra nova já vale para o database do servidor; a anterior deixou de funcionar. Os backups feitos até agora continuam abrindo só com a anterior.',
        proximo: null,
      );
    }
    if (r?['aviso'] case final String aviso) await _mensagem(aviso);
  }

  Future<void> _alterarComputador(String acao, DispositivoServidor pc) async {
    if (acao == 'excluir' &&
        !await _confirmar(
          _aprovar
              ? 'Excluir ${pc.nome}? Para conectar de novo, ele vai precisar de aprovação.'
              : 'Excluir ${pc.nome}? Com a aprovação desligada, ele entra de novo na próxima conexão.',
          'Excluir',
        )) {
      return;
    }
    if (acao == 'bloquear' &&
        !await _confirmar(
          'Bloquear ${pc.nome}? Ele é desconectado agora e não consegue entrar até ser liberado.',
          'Bloquear',
        )) {
      return;
    }
    await _alterar<Object?>('Atualizando o computador…', acao, {
      'computador': pc.id,
    });
  }

  // ------------------------------------------------------------------------------------------
  // Tela
  // ------------------------------------------------------------------------------------------

  @override
  Widget build(BuildContext context) => Scaffold(
    body: SafeArea(
      child: _naTelaDeLogin
          ? _telaDeLogin()
          : col(
              [
                _cabecalho(),
                divisor(altura: 1),
                if (_alerta() case final Widget alerta) alerta,
                if (_avisoRelogio case final String texto) _faixaDoRelogio(texto),
                Expanded(child: _corpo()),
              ],
              espaco: 0,
              cruzado: CrossAxisAlignment.stretch,
              idLayout: 'Grupo.painel_servidor.col.principal',
            ),
    ),
  );

  /// A mesma tela de login do Baiacu, com o baiacu de coroa. Sem o serviço ou sem database
  /// que abra, ninguém consegue entrar: a tela diz o motivo e oferece o caminho de volta.
  Widget _telaDeLogin() {
    final cores = Theme.of(context).colorScheme;
    // `espera`: a mensagem é de espera (conectando, serviço iniciando), não de erro; sai em cinza.
    final (String mensagem, String? botao, VoidCallback? acao, bool espera) = switch (null) {
      // Navegador sem conexão: tentando sozinho, ou desistiu e oferece tentar de novo.
      _ when kIsWeb && _ponte == null =>
        _falhaPonte == null
            ? ('Conectando ao servidor…', null, null, true)
            : (
                _falhaPonte!,
                'Tentar de novo',
                () {
                  _tentativasReconexao = 0;
                  unawaited(_abrirPonte());
                },
                false,
              ),
      _ when _servico == '' => ('', null, null, false),
      _ when _servico == 'ausente' => (
        'O serviço do Baiacu NFS-e Server não está instalado neste computador. Instale o serviço para entrar.',
        'Instalar serviço',
        _instalarServico,
        false,
      ),
      _ when _servico == 'parado' => (
        'O serviço do servidor está parado. Inicie o serviço para entrar.',
        'Iniciar serviço',
        () => _executar<Object?>('Iniciando o serviço…', 'iniciar'),
        false,
      ),
      _ when !_emExecucao || _fase == '' || _fase == 'iniciando' => (
        _ocupado ?? 'Aguarde o serviço do servidor iniciar.',
        null,
        null,
        true,
      ),
      _ when !_databaseOk => (
        'O database do servidor não abre. $_mensagemFase Escolha ou crie outro database para continuar.',
        'Escolher database',
        _abrirConfiguracao,
        false,
      ),
      _ => (_mensagemLogin, null, null, false),
    };
    final podeEntrar =
        _emExecucao && _databaseOk && _fase != '' && _fase != 'iniciando';
    return Stack(
      clipBehavior: Clip.hardEdge,
      children: [
        const Positioned.fill(child: FundoAcesso()),
        if (_redefinindoMaster && podeEntrar)
          RedefinirMaster(
            coroa: true,
            redefinir: _redefinirMaster,
            aoVoltar: () => setState(() => _redefinindoMaster = false),
          )
        else
          LoginBaiacu(
            coroa: true,
            entrarNoPainel: _entrarNoPainel,
            mensagem: mensagem,
            mensagemDeEspera: espera,
            ocupado: !podeEntrar || _entrando || _ocupado != null,
            aoRedefinir: podeEntrar
                ? () => setState(() => _redefinindoMaster = true)
                : null,
          ),
        if (_avisoLogin case final aviso?)
          Positioned(
            left: 0,
            right: 0,
            top: 16,
            child: Center(
              child: FaixaAvisoLogin(texto: aviso.texto, feito: aviso.feito),
            ),
          ),
        if (botao != null && acao != null)
          Positioned(
            left: 16,
            bottom: 16,
            child: Botao.contorno(
              botao,
              idLayout: 'Botao.painel_servidor.login.recuperar',
              desabilitado: _ocupado != null,
              aoClicar: acao,
            ),
          ),
        if (_versao.isNotEmpty)
          Positioned(
            right: 16,
            bottom: 12,
            child: Tx(
              'Versão $_versao',
              tam: Letra.apoio,
              cor: cores.onSurfaceVariant,
              idLayout: 'Texto.painel_servidor.login.versao',
            ),
          ),
      ],
    );
  }

  (String, Color) _situacao(ColorScheme cores) {
    if (_falhaPonte != null || _ponte?.semPermissao != null) {
      return ('Sem acesso ao serviço', cores.error);
    }
    return switch (_servico) {
      '' => ('Consultando o serviço…', CoresMapa.desligado),
      'ausente' => ('Serviço não instalado', cores.error),
      'parado' => ('Serviço parado', CoresMapa.desligado),
      'iniciando' => ('Iniciando…', CoresMapa.pendente),
      'parando' => ('Parando…', CoresMapa.pendente),
      _ => switch (_fase) {
        'em_execucao' => ('Em execução · porta $_porta', CoresMapa.conectado),
        // Linux: pausado pelo painel de terminal (o database segue aberto).
        'pausado' => ('Servidor pausado · porta $_porta', CoresMapa.pendente),
        'aguardando_configuracao' => (
          'Aguardando configuração',
          CoresMapa.pendente,
        ),
        'falha' => ('Com falha', cores.error),
        _ => ('Iniciando…', CoresMapa.pendente),
      },
    };
  }

  Widget _cabecalho() {
    final cores = Theme.of(context).colorScheme;
    final (situacao, cor) = _situacao(cores);
    final pendentes = _computadores.where((pc) => pc.pendente).length;
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 12, 16, 12),
      child: lin(
        [
          Ct(
            largura: 40,
            altura: 40,
            alinhar: Alignment.center,
            cor: cores.primaryContainer,
            raio: BorderRadius.circular(10),
            child: Icon(
              Icons.dns_outlined,
              color: cores.onPrimaryContainer,
              size: 22,
            ),
          ),
          Expanded(
            child: col(
              [
                const Tx(
                  'Baiacu NFS-e Server',
                  tam: Letra.titulo,
                  peso: FontWeight.bold,
                  idLayout: 'Texto.painel_servidor.titulo',
                ),
                lin(
                  [
                    Ct(largura: 8, altura: 8, forma: BoxShape.circle, cor: cor),
                    Flexible(
                      child: Tx(
                        _ocupado ?? situacao,
                        tam: Letra.apoio,
                        cor: cores.onSurfaceVariant,
                        linhas: 1,
                        corte: TextOverflow.ellipsis,
                        idLayout: 'Texto.painel_servidor.estado',
                      ),
                    ),
                  ],
                  espaco: 6,
                  idLayout: 'Grupo.painel_servidor.lin.estado',
                ),
              ],
              espaco: 2,
              justa: true,
              idLayout: 'Grupo.painel_servidor.col.cabecalho',
            ),
          ),
          Botao(
            pendentes > 0
                ? 'Gerenciar dispositivos ($pendentes aguardando)'
                : 'Gerenciar dispositivos',
            icone: Icons.devices_outlined,
            largura: TamanhosPainelServidor.gerenciarDispositivos.largura,
            altura: TamanhosPainelServidor.gerenciarDispositivos.altura,
            desabilitado: !_emExecucao,
            dica: _emExecucao ? null : 'Disponível com o serviço em execução.',
            idLayout: 'Botao.painel_servidor.gerenciarDispositivos',
            aoClicar: _abrirDispositivos,
          ),
          // No Linux o painel não tem log próprio: o que ele registra vai para o log do
          // servidor (o botão baixaria o mesmo arquivo de "Logs do servidor").
          if (_servidorWindows)
            Botao.texto(
              'Logs do painel',
              idLayout: 'Botao.painel_servidor.logsPainel',
              desabilitado: _logsPainel == null,
              aoClicar: () => _abrirLogs(_logsPainel),
            ),
          Botao.texto(
            'Logs do servidor',
            idLayout: 'Botao.painel_servidor.logsServidor',
            desabilitado: _logs == null,
            aoClicar: () => _abrirLogs(_logs),
          ),
          BotaoIcone(
            Icons.settings_outlined,
            idLayout: 'Botao.painel_servidor.configuracao',
            dica: 'Configurações do servidor',
            desabilitado: _ponte == null,
            aoClicar: _abrirConfiguracao,
          ),
          if (_usuario case final usuario?)
            BotaoIcone(
              Icons.logout,
              idLayout: 'Botao.painel_servidor.sair',
              dica:
                  'Sair do painel (${usuario['nome'] ?? usuario['login']}, nível ${usuario['nivel']})',
              desabilitado: _ocupado != null,
              aoClicar: _sair,
            ),
        ],
        espaco: Medida.espacoEntreCampos,
        idLayout: 'Grupo.painel_servidor.lin.cabecalho',
      ),
    );
  }

  /// O relógio do servidor está errado: faixa própria, que aparece junto com outro alerta.
  Widget _faixaDoRelogio(String texto) => Ct(
    idLayout: 'Faixa.painel_servidor.relogio',
    cor: CoresPainel.avisoFundo,
    padding: const EdgeInsets.fromLTRB(20, 8, 16, 8),
    child: lin([
      const Ico(
        Icones.hora,
        idLayout: 'Icone.painel_servidor.relogio',
        cor: CoresPainel.avisoIcone,
        tamanho: 20,
      ),
      Expanded(
        child: Tx(
          texto,
          cor: CoresPainel.avisoTexto,
          idLayout: 'Texto.painel_servidor.relogio',
        ),
      ),
    ], idLayout: 'Grupo.painel_servidor.lin.relogio'),
  );

  /// Faixa logo abaixo do cabeçalho quando algo precisa de atenção.
  Widget? _alerta() {
    final cores = Theme.of(context).colorScheme;
    final (
      String texto,
      String? botao,
      VoidCallback? acao,
      bool grave,
    ) = switch (null) {
      _ when _falhaPonte != null => (
        _falhaPonte!,
        'Tentar de novo',
        _abrirPonte,
        true,
      ),
      _ when _ponte?.semPermissao != null => (
        _ponte!.semPermissao!,
        null,
        null,
        true,
      ),
      _ when _servico == 'ausente' => (
        'O serviço do Baiacu NFS-e Server não está instalado neste computador: os computadores não conseguem conectar.',
        'Instalar serviço',
        _instalarServico,
        true,
      ),
      _ when _servico == 'parado' => (
        'O serviço está parado: os computadores não conseguem conectar.',
        'Iniciar serviço',
        () => _executar<Object?>('Iniciando o serviço…', 'iniciar'),
        true,
      ),
      _ when _emExecucao && _fase == 'aguardando_configuracao' => (
        'Escolha ou crie o database que o servidor vai usar.',
        'Configurar',
        _abrirConfiguracao,
        false,
      ),
      _ when _emExecucao && _fase == 'pausado' => (
        'O servidor está pausado: os computadores não conseguem conectar. Para retomar, use Retomar conexão do servidor no painel de terminal (baiacu-painel).',
        null,
        null,
        false,
      ),
      _ when _emExecucao && _fase == 'falha' => (
        _mensagemFase,
        'Configurações',
        _abrirConfiguracao,
        true,
      ),
      // Linux (Docker): o servidor não se atualiza sozinho; o aviso leva aos comandos.
      _
          when !_servidorWindows &&
              _usuario != null &&
              _atualizacao?['disponivel'] == true =>
        (
          'A versão ${_atualizacao!['versao']} do Baiacu NFS-e Server está disponível. Veja como atualizar em Configurações › Servidor › Atualizações.',
          'Ver como atualizar',
          _abrirConfiguracao,
          false,
        ),
      _ => ('', null, null, false),
    };
    if (texto.isEmpty) return null;
    // Falha: vermelho. Falta configurar: laranja claro, com o botão em laranja. As duas faixas
    // têm ids próprios: o editor de layout ajusta a cor de cada uma (fundo, texto, ícone e botão).
    final tipo = grave ? 'grave' : 'aviso';
    final fundo = grave ? cores.errorContainer : CoresPainel.avisoFundo;
    final frente = grave ? cores.onErrorContainer : CoresPainel.avisoTexto;
    return Ct(
      idLayout: 'Faixa.painel_servidor.alerta.$tipo',
      cor: fundo,
      padding: const EdgeInsets.fromLTRB(20, 8, 16, 8),
      child: lin([
        Ico(
          grave ? Icons.error_outline : Icons.info_outline,
          idLayout: 'Icone.painel_servidor.alerta.$tipo',
          cor: grave ? frente : CoresPainel.avisoIcone,
          tamanho: 20,
        ),
        Expanded(
          child: Tx(
            texto,
            cor: frente,
            idLayout: 'Texto.painel_servidor.alerta.$tipo',
          ),
        ),
        if (botao != null && acao != null)
          grave
              ? Botao.contorno(
                  botao,
                  idLayout: 'Botao.painel_servidor.alerta.$tipo',
                  desabilitado: _ocupado != null,
                  aoClicar: acao,
                )
              : Botao(
                  botao,
                  fundo: CoresPainel.avisoBotao,
                  cor: Colors.white,
                  idLayout: 'Botao.painel_servidor.alerta.$tipo',
                  desabilitado: _ocupado != null,
                  aoClicar: acao,
                ),
      ], idLayout: 'Grupo.painel_servidor.lin.alerta.$tipo'),
    );
  }

  Widget _corpo() {
    final cores = Theme.of(context).colorScheme;
    Widget titulo(String texto, String apoio, String id) => lin(
      [
        Tx(
          texto,
          tam: Letra.subtitulo,
          peso: FontWeight.bold,
          idLayout: 'Texto.painel_servidor.$id',
        ),
        Tx(
          apoio,
          tam: Letra.apoio,
          cor: cores.onSurfaceVariant,
          idLayout: 'Texto.painel_servidor.$id.apoio',
        ),
      ],
      espaco: 8,
      cruzado: CrossAxisAlignment.end,
      idLayout: 'Grupo.painel_servidor.lin.$id',
    );
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 16, 20, 20),
      child: col(
        [
          titulo('Computadores', _contagem(), 'computadores'),
          Expanded(
            flex: 3,
            child: MapaComputadores(
              computadores: _computadores,
              ativo: _recebendo,
              situacaoServidor: _situacao(cores).$1.split(' · ').first,
              porta: _configurado ? _porta : null,
            ),
          ),
          const SizedBox(height: 4),
          titulo(
            'Operações em tempo real',
            _operacoes.isEmpty ? '' : '${_operacoes.length} mais recentes',
            'operacoes',
          ),
          Expanded(
            flex: 2,
            child: ListaOperacoes(operacoes: _operacoes, ativo: _recebendo),
          ),
        ],
        cruzado: CrossAxisAlignment.stretch,
        idLayout: 'Grupo.painel_servidor.col.corpo',
      ),
    );
  }

  // ------------------------------------------------------------------------------------------
  // Configurações
  // ------------------------------------------------------------------------------------------

  /// Título com o X de fechar no canto, como nas janelas do programa (Esc também fecha).
  LinhaTitulo _tituloComX(BuildContext janela, List<Widget> titulo) =>
      LinhaTitulo([
        ...titulo,
        const Spacer(),
        BotaoIcone(
          Icons.close,
          dica: 'Fechar (Esc)',
          largura: TamanhosDialogos.botaoFecharEsc.largura,
          altura: TamanhosDialogos.botaoFecharEsc.altura,
          idLayout: 'TamanhosDialogos.botaoFecharEsc',
          aoClicar: () => Navigator.of(janela).pop(),
        ),
      ]);

  /// Sem ninguém no painel, a janela só tem os dois botões grandes: fica do tamanho deles.
  double? get _larguraConfiguracao => _configurado && _usuario != null
      ? TamanhosPainelServidor.configuracao.largura
      : TamanhosPainelServidor.primeiraConfiguracao.largura;

  Future<void> _abrirConfiguracao() async {
    if (_janelaConfiguracao != null) return;
    final dialogo = Dialogo(
      idLayout: 'Janela.painel_servidor.configuracao',
      largura: _larguraConfiguracao,
      titulo: (janela) =>
          _tituloComX(janela, [textoTitulo('Configurações do servidor')]),
      // Sem ninguém no painel (primeira vez ou database que não abre), só escolher ou criar.
      conteudo: (_) => _configurado && _usuario != null
          ? _configuracoes()
          : _primeiraConfiguracao(),
    );
    _janelaConfiguracao = dialogo;
    _preencherPainelWeb();
    if (_configurado && _usuario != null) {
      unawaited(_carregarCodigo());
      unawaited(_carregarLogs());
    }
    try {
      await _janela(dialogo);
    } finally {
      _janelaConfiguracao = null;
      // Fechou a janela sem salvar: o que foi digitado volta ao valor salvo.
      _descartarEdicoes();
      // Fechou a janela: o código volta a ficar oculto.
      _ocultarCodigo();
    }
  }

  /// Primeira vez: só as duas formas de começar.
  Widget _primeiraConfiguracao() => lin(
    [
      _opcaoGrande(
        Icons.folder_open_outlined,
        'Selecionar database',
        'Usar uma pasta database que já existe.',
        'selecionar',
        _selecionarDatabase,
      ),
      _opcaoGrande(
        Icons.add_circle_outline,
        'Criar novo database',
        'Começar do zero, com a conta MASTER.',
        'criar',
        _criarDatabase,
      ),
    ],
    principal: MainAxisAlignment.center,
    idLayout: 'Grupo.painel_servidor.lin.primeiraConfiguracao',
  );

  Widget _opcaoGrande(
    IconData icone,
    String titulo,
    String apoio,
    String id,
    Future<void> Function() acao,
  ) {
    final cores = Theme.of(context).colorScheme;
    final livre = _ocupado == null && _emExecucao;
    return Ct(
      largura: TamanhosPainelServidor.opcaoDatabase.largura,
      altura: TamanhosPainelServidor.opcaoDatabase.altura,
      padding: const EdgeInsets.all(16),
      cor: cores.surfaceContainerLow,
      borda: Border.all(color: cores.outlineVariant),
      raio: BorderRadius.circular(12),
      desabilitado: !livre,
      dica: livre ? null : 'Disponível com o serviço em execução.',
      aoClicar: livre ? acao : null,
      child: col(
        [
          Icon(icone, size: 28, color: cores.primary),
          Tx(
            titulo,
            tam: Letra.subtitulo,
            peso: FontWeight.bold,
            idLayout: 'Texto.painel_servidor.opcao.$id',
          ),
          Tx(
            apoio,
            tam: Letra.apoio,
            cor: cores.onSurfaceVariant,
            idLayout: 'Texto.painel_servidor.opcao.$id.apoio',
          ),
        ],
        espaco: 6,
        idLayout: 'Grupo.painel_servidor.col.opcao.$id',
      ),
    );
  }

  Widget _secao(String titulo, String id, List<Widget> itens) {
    final cores = Theme.of(context).colorScheme;
    return Ct(
      padding: const EdgeInsets.all(16),
      cor: cores.surfaceContainerLow,
      borda: Border.all(color: cores.outlineVariant),
      raio: BorderRadius.circular(12),
      child: col(
        [
          Tx(
            titulo,
            tam: Letra.subtitulo,
            peso: FontWeight.bold,
            idLayout: 'Texto.painel_servidor.secao.$id',
          ),
          ...itens,
        ],
        justa: true,
        cruzado: CrossAxisAlignment.stretch,
        idLayout: 'Grupo.painel_servidor.col.secao.$id',
      ),
    );
  }

  /// As configurações em abas; cada aba rola por dentro.
  Widget _configuracoes() {
    const calha = TamanhosPainelServidor.calhaConfiguracao;
    // Os cartões terminam onde termina a barra das abas; a barra de rolagem fica na calha à
    // direita deles, nunca por cima.
    Widget painel(String id, List<Widget> secoes) => Ct(
      padding: const EdgeInsets.only(top: 12),
      child: Rolagem(
        child: Padding(
          padding: const EdgeInsets.only(right: calha),
          child: col(
            secoes,
            justa: true,
            cruzado: CrossAxisAlignment.stretch,
            idLayout: 'Grupo.painel_servidor.aba.$id',
          ),
        ),
      ),
    );
    // A janela guarda a calha da barra dela à direita do conteúdo; as abas avançam sobre ela.
    return SizedBox(
      height: TamanhosPainelServidor.configuracao.altura,
      child: LayoutBuilder(
        builder: (context, limites) => OverflowBox(
          alignment: Alignment.topLeft,
          minWidth: limites.maxWidth + calha,
          maxWidth: limites.maxWidth + calha,
          child: _abasConfiguracao(painel, calha),
        ),
      ),
    );
  }

  Widget _abasConfiguracao(
    Widget Function(String, List<Widget>) painel,
    double calha,
  ) {
    return Abas(
      idLayout: 'Abas.painel_servidor.configuracao',
      calha: calha,
      secundaria: true,
      rotulos: const [
        ('Servidor', Icons.dns_outlined),
        ('Emissão', Icons.send_outlined),
        ('Cofre', Icons.lock_outlined),
        ('Backup', Icons.backup_outlined),
        ('Logs', Icons.article_outlined),
        ('WEB', Icons.language),
      ],
      aoMudar: (indice) {
        // Como no resto do programa: sair da aba sem salvar desfaz o que foi digitado.
        _descartarEdicoes();
        _redesenhar();
        if (indice == 4) unawaited(_carregarLogs());
      },
      paineis: [
        painel('servidor', [_abaServidor()]),
        painel('emissao', _abaEmissao()),
        painel('cofre', _abaCofre()),
        painel('backup', _abaBackup()),
        painel('logs', _abaLogs()),
        painel('painelWeb', _abaPainelWeb()),
      ],
    );
  }

  bool _ativarPainelWeb = false;

  void _preencherPainelWeb() {
    _ativarPainelWeb = _painelWebAtivo;
    _enderecoWeb.text = _enderecoWebSalvo;
    _portaWeb.text = '$_portaWebSalva';
    _caminhoPainel.text = _caminhoPainelSalvo;
  }

  /// O cartão Painel Servidor na tela difere do salvo (o botão Salvar só acende assim).
  bool get _painelWebAlterado =>
      _ativarPainelWeb != _painelWebAtivo ||
      _enderecoWeb.text.trim() != _enderecoWebSalvo ||
      _portaWeb.text.trim() != '$_portaWebSalva' ||
      _caminhoPainel.text.trim() != _caminhoPainelSalvo;

  /// A porta na tela difere da salva.
  bool get _portaAlterada => _campoPorta.text.trim() != '$_porta';

  bool _ativarBaiacuWeb = false;

  void _preencherBaiacuWeb() {
    _ativarBaiacuWeb = _baiacuWebAtivo;
    _limiteWeb.text = '$_limiteWebSalvo';
    _caminhoWeb.text = _caminhoWebSalvo;
  }

  /// O cartão Baiacu Cliente WEB na tela difere do salvo (o botão Salvar só acende assim).
  bool get _baiacuWebAlterado =>
      _ativarBaiacuWeb != _baiacuWebAtivo ||
      _limiteWeb.text.trim() != '$_limiteWebSalvo' ||
      _caminhoWeb.text.trim() != _caminhoWebSalvo;

  void _editarCamposBaiacuWeb(String _) {
    final alterado = _baiacuWebAlterado;
    if (alterado == _editarBaiacuWeb) return;
    _editarBaiacuWeb = alterado;
    _redesenhar();
  }

  Future<void> _salvarBaiacuWeb() async {
    final limite = int.tryParse(_limiteWeb.text.trim());
    if (limite == null || limite < 1 || limite > _limiteWebMaximo) {
      await _mensagem(
        'Informe um máximo de 1 a $_limiteWebMaximo conexões ao mesmo tempo.',
      );
      return;
    }
    final recusa = _recusaDoCaminho(_caminhoWeb.text, _caminhoPainelSalvo);
    if (recusa != null) {
      await _mensagem(recusa);
      return;
    }
    final resposta = await _alterar<Map<String, dynamic>>(
      'Salvando o Baiacu Cliente WEB…',
      'cliente_web',
      {
        'ativo': _ativarBaiacuWeb,
        'limite': limite,
        'caminho': _caminhoWeb.text.trim(),
      },
    );
    if (resposta == null || !mounted) return;
    _editarBaiacuWeb = false;
    final baiacu = resposta['cliente_web'] as Map<String, dynamic>?;
    _baiacuWebAtivo = baiacu?['ativo'] == true;
    _limiteWebSalvo = baiacu?['limite'] as int? ?? limite;
    _caminhoWebSalvo = baiacu?['caminho'] as String? ?? _caminhoWebSalvo;
    _preencherBaiacuWeb();
    if (resposta['aviso'] case final String aviso) await _mensagem(aviso);
    _redesenhar();
  }

  /// Volta os campos ao que está salvo no serviço.
  void _descartarEdicoes() {
    _preencherPainelWeb();
    _editarPainelWeb = false;
    _preencherBaiacuWeb();
    _editarBaiacuWeb = false;
    _campoPorta.text = '$_porta';
    _portaEditada = false;
    _toleranciaEditada = false;
    _preencherTolerancia();
  }

  void _editarEnderecoWeb(String _) {
    final alterado = _painelWebAlterado;
    if (alterado == _editarPainelWeb) return;
    _editarPainelWeb = alterado;
    _redesenhar();
  }

  /// Digitar na porta acende ou apaga o Salvar porta (voltar ao valor salvo apaga).
  bool _portaEditada = false;
  void _editarPorta(String _) {
    final alterada = _portaAlterada;
    if (alterada == _portaEditada) return;
    _portaEditada = alterada;
    _redesenhar();
  }

  Future<void> _salvarPainelWeb() async {
    final porta = int.tryParse(_portaWeb.text.trim());
    final endereco = _enderecoWeb.text.trim();
    if (porta == null || porta < 1 || porta > 65535) {
      await _mensagem('Informe uma porta HTTPS entre 1 e 65535.');
      return;
    }
    final recusa = _recusaDoCaminho(_caminhoPainel.text, _caminhoWebSalvo);
    if (recusa != null) {
      await _mensagem(recusa);
      return;
    }
    final resposta = await _alterar<Map<String, dynamic>>(
      'Salvando o Painel Servidor…',
      'painel_web',
      {
        'ativo': _ativarPainelWeb,
        'endereco': endereco,
        'porta': porta,
        'caminho': _caminhoPainel.text.trim(),
      },
    );
    if (resposta == null || !mounted) return;
    _editarPainelWeb = false;
    final web = resposta['painel_web'] as Map<String, dynamic>?;
    _painelWebAtivo = web?['ativo'] == true;
    _enderecoWebSalvo = web?['endereco'] as String? ?? endereco;
    _portaWebSalva = web?['porta'] as int? ?? porta;
    _caminhoPainelSalvo = web?['caminho'] as String? ?? _caminhoPainelSalvo;
    _preencherPainelWeb();
    if (resposta['aviso'] case final String aviso) await _mensagem(aviso);
    _redesenhar();
  }

  /// O maior máximo de conexões que o servidor aceita (`LIMITE_WEB_MAXIMO`, config.rs).
  static const _limiteWebMaximo = 500;

  /// A regra do servidor para os caminhos da aba WEB (`normalizar_caminho` e `caminho_valido`,
  /// config.rs), conferida antes de pedir a senha, como no terminal. Devolve o motivo da recusa.
  static String? _recusaDoCaminho(String caminho, String outro) {
    String normal(String c) {
      final nome = c.trim().replaceAll(RegExp(r'^/+|/+$'), '');
      return nome.isEmpty ? '/' : '/$nome/';
    }

    final escolhido = normal(caminho);
    if (escolhido != '/' &&
        !RegExp(r'^/[a-z0-9](?:[a-z0-9-]{0,30}[a-z0-9])?/$').hasMatch(escolhido)) {
      return 'Use no caminho só letras minúsculas, números e hífen, como /baiacu/ ou /admin/ (ou / para a raiz).';
    }
    if (escolhido == normal(outro)) {
      return 'O caminho do Painel Servidor e o do Baiacu Cliente WEB precisam ser diferentes.';
    }
    return null;
  }

  /// Aba WEB: o cartão Painel Servidor (o painel pelo navegador, com o IP e a porta da aba) e o
  /// cartão Baiacu Cliente WEB (o Baiacu pelo navegador, no mesmo IP e porta).
  List<Widget> _abaPainelWeb() {
    final livre = _ocupado == null && _usuario != null;
    // O endereço e a porta salvos são os mesmos em que a porta WEB escuta (vazio: localhost).
    final host = _enderecoWebSalvo.isEmpty ? 'localhost' : _enderecoWebSalvo;
    final url = 'https://$host:$_portaWebSalva$_caminhoPainelSalvo';
    final urlBaiacu = 'https://$host:$_portaWebSalva$_caminhoWebSalvo';
    // O IP e a porta servem aos dois cartões: ficam editáveis se qualquer um estiver marcado.
    final portaWeb = _ativarPainelWeb || _ativarBaiacuWeb;
    return [
      _secao('Painel Servidor', 'painelWeb', [
        Marcar(
          valor: _ativarPainelWeb,
          rotulo: 'Ativar Painel Servidor',
          desabilitado: !livre || kIsWeb,
          aoMudar: (valor) {
            _ativarPainelWeb = valor == true;
            _editarPainelWeb = _painelWebAlterado;
            _redesenhar();
          },
          idLayout: 'Marcar.painel_servidor.painelWeb',
        ),
        lin(
          [
            CampoTexto(
              idLayout: 'Campo.painel_servidor.enderecoWeb',
              rotulo: 'IP ou domínio',
              controle: _enderecoWeb,
              largura: TamanhosPainelServidor.enderecoWeb.largura,
              altura: TamanhosPainelServidor.enderecoWeb.altura,
              desabilitado: !livre || !portaWeb,
              aoMudar: _editarEnderecoWeb,
            ),
            CampoTexto(
              idLayout: 'Campo.painel_servidor.portaWeb',
              rotulo: 'Porta HTTPS',
              controle: _portaWeb,
              largura: TamanhosPainelServidor.porta.largura,
              altura: TamanhosPainelServidor.porta.altura,
              maximo: 5,
              ocultarContador: true,
              mascara: (s) => s.replaceAll(RegExp(r'[^0-9]'), ''),
              desabilitado: !livre || !portaWeb,
              aoMudar: _editarEnderecoWeb,
            ),
            CampoTexto(
              idLayout: 'Campo.painel_servidor.caminhoPainel',
              rotulo: 'Caminho do painel',
              controle: _caminhoPainel,
              largura: TamanhosPainelServidor.caminhoWeb.largura,
              altura: TamanhosPainelServidor.caminhoWeb.altura,
              // Pelo navegador, mudar o caminho do painel tiraria a própria página do ar.
              desabilitado: !livre || !_ativarPainelWeb || kIsWeb,
              aoMudar: _editarEnderecoWeb,
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.painel_servidor.lin.enderecoWeb',
        ),
        _apoio(
          'Abre este painel no navegador. Ele escuta no IP e na porta informados: vazio ou localhost, só este computador; um IPv4 deste computador, só esse endereço; outro IPv4 (como o IP público de uma VPS) ou um domínio, todas as redes deste computador. Para um domínio, aponte o DNS para o servidor e configure um certificado HTTPS para esse nome. O IP, a porta e o certificado valem também para o Baiacu Cliente WEB. O caminho é o que vem depois do endereço, como /admin/: só letras minúsculas, números e hífen, ou / para a raiz.',
          'explicacaoPainelWeb',
        ),
        if (kIsWeb)
          _apoio(
            'O caminho do painel muda pelo painel do servidor no Windows ou pelo terminal do servidor.',
            'caminhoPainelSoLocal',
          ),
        if (_painelWebAtivo) _apoio(url, 'urlPainelWeb'),
        // O que o serviço informou: onde escuta de verdade, ou por que não conseguiu.
        if ((_painelWebAtivo || _baiacuWebAtivo) && _escutaWeb.isNotEmpty)
          Tx(
            _escutaWeb,
            tam: Letra.apoio,
            cor: _escutaWebFalhou
                ? Theme.of(context).colorScheme.error
                : Theme.of(context).colorScheme.onSurfaceVariant,
            idLayout: 'Texto.painel_servidor.escutaPainelWeb',
          ),
        // Do tamanho do texto, como os outros botões das abas.
        lin([
          Botao.contorno(
            'Salvar Painel Servidor',
            icone: Icons.save_outlined,
            idLayout: 'Botao.painel_servidor.salvarPainelWeb',
            desabilitado: !livre || !_painelWebAlterado,
            aoClicar: _salvarPainelWeb,
          ),
        ], idLayout: 'Grupo.painel_servidor.lin.salvarPainelWeb'),
      ]),
      _secao('Baiacu Cliente WEB', 'baiacuWeb', [
        Marcar(
          valor: _ativarBaiacuWeb,
          rotulo: 'Ativar Baiacu Cliente WEB',
          desabilitado: !livre,
          aoMudar: (valor) {
            _ativarBaiacuWeb = valor == true;
            _editarBaiacuWeb = _baiacuWebAlterado;
            _redesenhar();
          },
          idLayout: 'Marcar.painel_servidor.baiacuWeb',
        ),
        lin(
          [
            CampoTexto(
              idLayout: 'Campo.painel_servidor.caminhoBaiacuWeb',
              rotulo: 'Caminho do Baiacu',
              controle: _caminhoWeb,
              largura: TamanhosPainelServidor.caminhoWeb.largura,
              altura: TamanhosPainelServidor.caminhoWeb.altura,
              desabilitado: !livre || !_ativarBaiacuWeb,
              aoMudar: _editarCamposBaiacuWeb,
            ),
            CampoTexto(
              idLayout: 'Campo.painel_servidor.limiteWeb',
              rotulo: 'Máximo de conexões',
              controle: _limiteWeb,
              largura: TamanhosPainelServidor.limiteWeb.largura,
              altura: TamanhosPainelServidor.limiteWeb.altura,
              maximo: 3,
              ocultarContador: true,
              mascara: (s) => s.replaceAll(RegExp(r'[^0-9]'), ''),
              desabilitado: !livre || !_ativarBaiacuWeb,
              aoMudar: _editarCamposBaiacuWeb,
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.painel_servidor.lin.baiacuWeb',
        ),
        _apoio(
          'Abre o Baiacu no navegador, sem instalar nada no computador. Cada navegador é uma conexão e entra como mais um computador: aparece em Computadores, passa pela aprovação de acesso quando ela está ligada e entra com o usuário e a senha do Baiacu. Usa o IP, a porta e o certificado HTTPS do Painel Servidor. Máximo de conexões: de 1 a $_limiteWebMaximo navegadores ao mesmo tempo. O caminho segue a mesma regra do caminho do painel e precisa ser diferente dele.',
          'explicacaoBaiacuWeb',
        ),
        if (_baiacuWebAtivo) _apoio(urlBaiacu, 'urlBaiacuWeb'),
        if (_baiacuWebAtivo && !_baiacuWebInstalado)
          Tx(
            'O Baiacu Cliente WEB não está instalado neste servidor. Atualize o Baiacu NFS-e Server.',
            tam: Letra.apoio,
            cor: Theme.of(context).colorScheme.error,
            idLayout: 'Texto.painel_servidor.baiacuWebAusente',
          ),
        lin([
          Botao.contorno(
            'Salvar Baiacu Cliente WEB',
            icone: Icons.save_outlined,
            idLayout: 'Botao.painel_servidor.salvarBaiacuWeb',
            desabilitado: !livre || !_baiacuWebAlterado,
            aoClicar: _salvarBaiacuWeb,
          ),
        ], idLayout: 'Grupo.painel_servidor.lin.salvarBaiacuWeb'),
      ]),
    ];
  }

  Tx _apoio(String texto, String id) => Tx(
    texto,
    tam: Letra.apoio,
    cor: Theme.of(context).colorScheme.onSurfaceVariant,
    idLayout: 'Texto.painel_servidor.$id',
  );

  /// Mexer nas regras e nos logs pede o serviço em execução (quem guarda é ele).
  bool get _regrasLivres =>
      _ocupado == null && _emExecucao && _regras.isNotEmpty;

  List<Widget> _abaEmissao() {
    final livre = _regrasLivres;
    return [
      _secao('Ambiente, série e número', 'ambiente', [
        Marcar(
          valor: _regras['ambiente_fixo'] == true,
          rotulo:
              'Manter ambiente, série e número iguais em todos os computadores',
          desabilitado: !livre,
          aoMudar: (v) => _definirRegras({'ambiente_fixo': v == true}),
          idLayout: 'Marcar.painel_servidor.ambienteFixo',
          // Coluna de largura limitada: o rótulo quebra se a janela for estreita.
          quebrar: true,
        ),
        _apoio(
          'Ligado: cada prestador usa o ambiente, a série e a numeração gravados no servidor, e nenhum computador consegue mudar. Desligado: cada computador escolhe o próprio ambiente; a série e a numeração de cada ambiente continuam sendo do prestador, e o servidor reserva cada número na hora da emissão, sem repetir entre os computadores.',
          'explicacaoAmbiente',
        ),
      ]),
    ];
  }

  List<Widget> _abaCofre() {
    final livre = _regrasLivres;
    final automatico = _regras['cofre_automatico'] == true;
    return [
      _secao('Sincronização automática', 'cofreAutomatico', [
        Marcar(
          valor: automatico,
          rotulo: 'Sincronizar o Cofre automaticamente',
          desabilitado: !livre,
          aoMudar: (v) => _definirRegras({'cofre_automatico': v == true}),
          idLayout: 'Marcar.painel_servidor.cofreAutomatico',
          // Coluna de largura limitada: o rótulo quebra se a janela for estreita.
          quebrar: true,
        ),
        lin(
          [
            ListaSuspensa(
              estado: _cofreAmbientes,
              rotulo: 'Ambientes',
              largura: TamanhosPainelServidor.listaAmbientes.largura!,
              altura: TamanhosPainelServidor.listaAmbientes.altura,
              buscar: false,
              desabilitado: !livre,
              idLayout: 'Lista.painel_servidor.cofreAmbientes',
              aoSelecionar: (v) {
                if (v != null && v != _regras['cofre_ambientes']) {
                  unawaited(_definirRegras({'cofre_ambientes': v}));
                }
              },
            ),
            ListaSuspensa(
              estado: _cofreIntervalo,
              rotulo: 'Intervalo',
              largura: TamanhosPainelServidor.listaCurta.largura!,
              altura: TamanhosPainelServidor.listaCurta.altura,
              buscar: false,
              desabilitado: !livre || !automatico,
              idLayout: 'Lista.painel_servidor.cofreIntervalo',
              aoSelecionar: (v) {
                final minutos = int.tryParse(v ?? '');
                if (minutos != null && minutos != _regras['cofre_intervalo']) {
                  unawaited(_definirRegras({'cofre_intervalo': minutos}));
                }
              },
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.painel_servidor.lin.cofreAutomatico',
        ),
        _apoio(
          'O servidor consulta no ADN as notas de todos os prestadores com certificado, com ou sem computador conectado. "Somente o ambiente em uso" usa o ambiente gravado em cada prestador. A primeira rodada acontece depois que alguém entra no servidor desde que o serviço iniciou. Sem internet, tenta de novo em 5, 10, 20 e 40 minutos.',
          'explicacaoCofreAutomatico',
        ),
      ]),
      _secao('Sincronização pelos computadores', 'cofreManual', [
        Marcar(
          valor: _regras['sincronizacao_manual'] != false,
          rotulo: 'Permitir que os computadores sincronizem o prestador em uso',
          desabilitado: !livre,
          aoMudar: (v) => _definirRegras({'sincronizacao_manual': v == true}),
          idLayout: 'Marcar.painel_servidor.sincronizacaoManual',
          // Coluna de largura limitada: o rótulo quebra se a janela for estreita.
          quebrar: true,
        ),
        _apoio(
          'Permitido: o botão Sincronizar do Cofre funciona nos computadores, e o servidor decide se consulta. Ele não repete uma consulta do mesmo prestador e ambiente feita há menos de 1 minuto, nem consulta o mesmo prestador duas vezes ao mesmo tempo. Desativado: o botão fica desabilitado e as notas chegam pela sincronização automática.',
          'explicacaoCofreManual',
        ),
      ]),
      _secao('Banco de notas', 'bancoNotas', [
        _apoio(
          'Confere se o banco de notas do Cofre está íntegro e refaz a cópia de segurança. O servidor também confere sozinho ao iniciar e depois de cada sincronização automática.',
          'explicacaoBancoNotas',
        ),
        lin(
          [
            Botao.contorno(
              'Conferir e copiar agora',
              icone: Icons.verified_outlined,
              idLayout: 'Botao.painel_servidor.conferirNotas',
              desabilitado: _ocupado != null || !_bancoAberto,
              aoClicar: _conferirNotas,
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.painel_servidor.lin.conferirNotas',
        ),
      ]),
    ];
  }

  List<Widget> _abaBackup() {
    final livre = _ocupado == null;
    return [
      _secao('Backup', 'backup', [
        _apoio(
          'O backup é um arquivo .zip com os dados (cadastros, certificados, usuários, séries e numerações), com as notas do Cofre ou com os dois. Ele é feito com o servidor funcionando.',
          'explicacaoBackup',
        ),
        lin(
          [
            Botao(
              'Fazer backup…',
              icone: Icons.save_alt,
              idLayout: 'Botao.painel_servidor.fazerBackup',
              desabilitado: !livre || !_bancoAberto,
              aoClicar: _fazerBackup,
            ),
            Botao.contorno(
              'Restaurar backup…',
              icone: Icons.settings_backup_restore,
              idLayout: 'Botao.painel_servidor.restaurarBackup',
              desabilitado: !livre || _servico == 'ausente',
              aoClicar: _restaurarBackup,
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.painel_servidor.lin.backup',
        ),
        _apoio(
          'Restaurar troca os bancos do servidor pelos do backup. O serviço para por alguns segundos e os computadores conectados precisam entrar de novo.',
          'avisoRestaurar',
        ),
      ]),
      _secao('Senha mestra', 'senhaMestra', [
        _apoio(
          'Troca a senha mestra de recuperação do database. Pede a senha de um usuário de nível 4. O serviço para por alguns segundos e os computadores conectados precisam entrar de novo.',
          'explicacaoSenhaMestra',
        ),
        lin(
          [
            Botao.contorno(
              'Nova senha mestra…',
              icone: Icons.key,
              idLayout: 'Botao.painel_servidor.novaSenhaMestra',
              desabilitado: !livre || _servico == 'ausente',
              aoClicar: _trocarSenhaMestra,
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.painel_servidor.lin.senhaMestra',
        ),
      ]),
    ];
  }

  String _ocupacaoLogs() {
    final s = _logsServico;
    if (s.isEmpty) return 'Conferindo o espaço ocupado pelos logs…';
    final n = (s['arquivos'] as num?)?.toInt() ?? 0;
    if (n == 0) return 'Ainda não há logs gravados.';
    final total = ((s['total_bytes'] as num?) ?? 0).toDouble();
    final tamanho = total >= 1048576
        ? '${(total / 1048576).toStringAsFixed(1)} MB'
        : '${(total / 1024).toStringAsFixed(0)} KB';
    return 'Hoje os logs do serviço ocupam $tamanho em $n arquivo${n == 1 ? '' : 's'}.';
  }

  List<Widget> _abaLogs() {
    final livre = _ocupado == null && _emExecucao && _logsServico.isNotEmpty;
    return [
      _secao('Logs', 'logs', [
        _apoio(
          'Os logs registram o que o servidor fez (conexões, emissões, consultas, erros) e são o que o suporte usa para descobrir a causa de um problema. Um arquivo por dia; quando o total passa do limite ou do prazo, os mais antigos são apagados sozinhos. Os logs do painel seguem a mesma configuração.',
          'explicacaoLogs',
        ),
        _apoio(_ocupacaoLogs(), 'ocupacaoLogs'),
        lin(
          [
            ListaSuspensa(
              estado: _logsTamanho,
              rotulo: 'Espaço máximo',
              largura: TamanhosPainelServidor.listaCurta.largura!,
              altura: TamanhosPainelServidor.listaCurta.altura,
              buscar: false,
              desabilitado: !livre,
              idLayout: 'Lista.painel_servidor.logsTamanho',
              aoSelecionar: (v) {
                final mb = int.tryParse(v ?? '');
                if (mb != null && mb != _logsServico['max_mb']) {
                  unawaited(_configurarLogs(maxMb: mb));
                }
              },
            ),
            ListaSuspensa(
              estado: _logsPrazo,
              rotulo: 'Guardar por',
              largura: TamanhosPainelServidor.listaCurta.largura!,
              altura: TamanhosPainelServidor.listaCurta.altura,
              buscar: false,
              desabilitado: !livre,
              idLayout: 'Lista.painel_servidor.logsPrazo',
              aoSelecionar: (v) {
                final dias = int.tryParse(v ?? '');
                if (dias != null && dias != _logsServico['dias']) {
                  unawaited(_configurarLogs(dias: dias));
                }
              },
            ),
            ListaSuspensa(
              estado: _logsNivel,
              rotulo: 'Nível do log',
              largura: TamanhosPainelServidor.listaNivelLog.largura!,
              altura: TamanhosPainelServidor.listaNivelLog.altura,
              buscar: false,
              desabilitado: !livre,
              idLayout: 'Lista.painel_servidor.logsNivel',
              aoSelecionar: (v) {
                if (v != null && v != (_logsServico['nivel'] ?? 'normal')) {
                  unawaited(_configurarLogs(nivel: v));
                }
              },
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.painel_servidor.lin.logs',
        ),
        _apoio(
          _explicacaoNivelLog('${_logsServico['nivel'] ?? 'normal'}'),
          'explicacaoNivelLog',
        ),
        Marcar(
          valor: _logsServico['mascarar'] != false,
          rotulo: 'Mascarar CPF, CNPJ e e-mail nos logs (recomendado)',
          desabilitado: !livre,
          aoMudar: (v) => _configurarLogs(mascarar: v == true),
          idLayout: 'Marcar.painel_servidor.logsMascarar',
          // Coluna de largura limitada: o rótulo quebra se a janela for estreita.
          quebrar: true,
        ),
        _apoio(
          'Senhas, certificados e XMLs completos nunca vão para os logs.',
          'logsNunca',
        ),
      ]),
    ];
  }

  /// Linux (Docker): quando procurou, o erro da última procura e, com versão nova, os comandos
  /// que atualizam o servidor (ele não se troca sozinho).
  List<Widget> _atualizacaoDocker(
    ColorScheme cores,
    Map<String, dynamic>? atualizacao,
  ) {
    final consultado = atualizacao?['consultado_em'];
    final erro = atualizacao?['erro'];
    final comandos = [
      for (final c in (atualizacao?['comandos'] as List?) ?? const []) '$c',
    ];
    final disponivel = atualizacao?['disponivel'] == true;
    return [
      Tx(
        [
          if (consultado is int)
            'Última procura: ${_dataHoraProcura(consultado)}.'
          else
            'O servidor ainda não procurou versão nova.',
          'Ele procura sozinho a cada 12 horas.',
          if (erro is String) 'A última tentativa falhou: $erro',
        ].join(' '),
        tam: Letra.apoio,
        cor: cores.onSurfaceVariant,
        idLayout: 'Texto.painel_servidor.procuraAtualizacao',
      ),
      if (disponivel &&
          atualizacao?['docker'] == true &&
          comandos.isNotEmpty) ...[
        Tx(
          'Para atualizar, faça um backup e rode estes comandos no servidor, na pasta do compose.yaml. A pasta dados é mantida; os computadores conectados precisam conectar de novo.',
          idLayout: 'Texto.painel_servidor.comoAtualizar',
        ),
        Tx(
          comandos.join('\n'),
          fonte: 'Consolas',
          tam: Letra.codigo,
          selecionavel: true,
          idLayout: 'Texto.painel_servidor.comandosAtualizacao',
        ),
      ] else if (disponivel)
        Tx(
          'Baixe o pacote da versão nova na página da versão: ${atualizacao?['pagina'] ?? ''}',
          selecionavel: true,
          idLayout: 'Texto.painel_servidor.paginaAtualizacao',
        ),
    ];
  }

  static String _dataHoraProcura(int segundos) {
    final h = DateTime.fromMillisecondsSinceEpoch(segundos * 1000);
    String d(int n) => n.toString().padLeft(2, '0');
    return '${d(h.day)}/${d(h.month)}/${h.year} às ${d(h.hour)}:${d(h.minute)}';
  }

  Widget _abaServidor() {
    final cores = Theme.of(context).colorScheme;
    final livre = _ocupado == null;
    final atualizacao = _atualizacao;
    final disponivel = atualizacao?['disponivel'] == true;
    return col(
      [
        _secao('Database', 'database', [
          Tx(
            _database ?? '',
            fonte: 'Consolas',
            tam: Letra.codigo,
            selecionavel: true,
            idLayout: 'Texto.painel_servidor.database',
          ),
          lin(
            [
              Botao.contorno(
                'Selecionar outro database',
                icone: Icons.folder_open_outlined,
                idLayout: 'Botao.painel_servidor.trocarDatabase',
                desabilitado: !livre || !_emExecucao,
                aoClicar: _selecionarDatabase,
              ),
              Botao.contorno(
                'Criar novo database',
                icone: Icons.add_circle_outline,
                idLayout: 'Botao.painel_servidor.criarOutroDatabase',
                desabilitado: !livre || !_emExecucao,
                aoClicar: _criarDatabase,
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.painel_servidor.lin.database',
          ),
        ]),
        _secao('Conexão', 'conexao', [
          lin(
            [
              CampoTexto(
                idLayout: 'Campo.painel_servidor.porta',
                rotulo: 'Porta',
                controle: _campoPorta,
                largura: TamanhosPainelServidor.porta.largura,
                altura: TamanhosPainelServidor.porta.altura,
                maximo: 5,
                ocultarContador: true,
                mascara: (s) => s.replaceAll(RegExp(r'[^0-9]'), ''),
                desabilitado: !livre,
                aoMudar: _editarPorta,
                aoEnviar: (_) => _salvarPorta(),
              ),
              Botao.contorno(
                'Salvar porta',
                idLayout: 'Botao.painel_servidor.salvarPorta',
                desabilitado: !livre || !_portaAlterada,
                aoClicar: _salvarPorta,
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.painel_servidor.lin.porta',
          ),
          Tx(
            'O servidor recebe conexões em todas as redes deste computador. Em cada computador cliente, informe o endereço deste servidor (IP da rede local, nome ou VPN) e esta porta.',
            tam: Letra.apoio,
            cor: cores.onSurfaceVariant,
            idLayout: 'Texto.painel_servidor.explicacaoPorta',
          ),
          lin(
            [
              CampoTexto(
                idLayout: 'Campo.painel_servidor.toleranciaQueda',
                rotulo: 'Tolerância a quedas',
                controle: _campoTolerancia,
                largura: TamanhosPainelServidor.campoTolerancia.largura,
                altura: TamanhosPainelServidor.campoTolerancia.altura,
                maximo: 6,
                ocultarContador: true,
                mascara: (s) => s.replaceAll(RegExp(r'[^0-9,.]'), ''),
                desabilitado: !_regrasLivres,
                aoMudar: _editarTolerancia,
                aoEnviar: (_) => _salvarTolerancia(),
              ),
              ListaSuspensa(
                estado: _unidadeTolerancia,
                rotulo: 'Unidade',
                largura: TamanhosPainelServidor.listaUnidadeTolerancia.largura!,
                altura: TamanhosPainelServidor.listaUnidadeTolerancia.altura,
                buscar: false,
                desabilitado: !_regrasLivres,
                idLayout: 'Lista.painel_servidor.unidadeTolerancia',
                aoSelecionar: _trocarUnidadeTolerancia,
              ),
              Botao.contorno(
                'Salvar tolerância',
                idLayout: 'Botao.painel_servidor.salvarTolerancia',
                desabilitado: !_regrasLivres || !_toleranciaEditada,
                aoClicar: _salvarTolerancia,
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.painel_servidor.lin.tolerancia',
          ),
          Tx(
            'Vale de ${rotuloTolerancia(_toleranciaMinima)} a ${rotuloTolerancia(_toleranciaMaxima)}. Se a conexão de um computador cair (rede instável, Wi-Fi, VPN), o Baiacu cobre a tela com um aviso e reconecta sozinho, sem perder o que estava aberto. Durante esse tempo o servidor guarda a sessão, as edições em andamento e o resultado das operações que estavam a caminho. Depois dele, o computador volta para a tela de entrada. Reiniciar, pausar ou atualizar o servidor encerra as sessões: os computadores entram de novo.',
            tam: Letra.apoio,
            cor: cores.onSurfaceVariant,
            idLayout: 'Texto.painel_servidor.explicacaoTolerancia',
          ),
        ]),
        _secao('Código de acesso', 'codigo', [
          lin(
            [
              Expanded(
                // O código de acesso nunca vai para o log, nem se um dia aparecer inteiro.
                child: ForaDaTrilha(
                  resumo: 'Código de acesso: oculto',
                  child: CampoTexto(
                    idLayout: 'Campo.painel_servidor.codigo',
                    controle: _mascaraCodigo,
                    somenteLeitura: true,
                    alinhamento: TextAlign.center,
                    // Mesmo tamanho dos outros campos: o código mascarado não pode passar da
                    // altura do campo.
                    estilo: const TextStyle(
                      fontSize: Letra.campo,
                      fontFamily: 'Consolas',
                      letterSpacing: 1.5,
                    ),
                  ),
                ),
              ),
              BotaoIcone(
                _codigoVisivel ? Icons.visibility_off : Icons.visibility,
                dica: _codigoVisivel ? 'Ocultar o código' : 'Mostrar o código',
                desabilitado: _codigo == null,
                idLayout: 'Botao.painel_servidor.verCodigo',
                aoClicar: _alternarCodigo,
              ),
              ValueListenableBuilder<bool>(
                valueListenable: _codigoCopiado,
                builder: (_, copiado, _) => BotaoIcone(
                  copiado ? Icons.check : Icons.content_copy,
                  dica: copiado ? 'Código copiado' : 'Copiar código de acesso',
                  desabilitado: _codigo == null,
                  idLayout: 'Botao.painel_servidor.copiarCodigo',
                  aoClicar: _copiarCodigo,
                ),
              ),
            ],
            espaco: 4,
            idLayout: 'Grupo.painel_servidor.lin.codigo',
          ),
          Tx(
            'Cole este código no perfil de conexão de cada computador cliente.',
            tam: Letra.apoio,
            cor: cores.onSurfaceVariant,
            idLayout: 'Texto.painel_servidor.instrucaoCodigo',
          ),
          lin(
            [
              Botao.contorno(
                'Gerar novo código',
                icone: Icons.refresh,
                idLayout: 'Botao.painel_servidor.gerarCodigo',
                desabilitado: !livre || !_emExecucao,
                aoClicar: _gerarCodigo,
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.painel_servidor.lin.gerarCodigo',
          ),
        ]),
        _secao('Serviço', 'servico', [
          Tx(
            _mensagemFase.isNotEmpty && _emExecucao
                ? _mensagemFase
                : _situacao(cores).$1,
            idLayout: 'Texto.painel_servidor.servico',
          ),
          lin(
            [
              Botao.contorno(
                'Reiniciar serviço',
                icone: Icons.restart_alt,
                idLayout: 'Botao.painel_servidor.reiniciar',
                desabilitado: !livre || _servico == 'ausente',
                aoClicar: () =>
                    _alterar<Object?>('Reiniciando o serviço…', 'reiniciar'),
              ),
              if (!kIsWeb && _emExecucao)
                Botao.contorno(
                  'Parar serviço',
                  icone: Icons.stop_circle_outlined,
                  idLayout: 'Botao.painel_servidor.parar',
                  desabilitado: !livre,
                  aoClicar: () async {
                    if (await _confirmar(
                      'Com o serviço parado, nenhum computador consegue usar o servidor. Ele volta a iniciar sozinho quando o Windows reiniciar.',
                      'Parar serviço',
                    )) {
                      await _alterar<Object?>('Parando o serviço…', 'parar');
                    }
                  },
                )
              else if (!kIsWeb)
                Botao.contorno(
                  'Iniciar serviço',
                  icone: Icons.play_circle_outline,
                  idLayout: 'Botao.painel_servidor.iniciar',
                  desabilitado: !livre || _servico == 'ausente',
                  aoClicar: () =>
                      _executar<Object?>('Iniciando o serviço…', 'iniciar'),
                ),
            ],
            quebra: true,
            idLayout: 'Grupo.painel_servidor.lin.servico',
          ),
        ]),
        if (!kIsWeb || !_servidorWindows)
          _secao('Atualizações', 'atualizacoes', [
            Tx(
              [
                if (_versao.isNotEmpty) 'Versão instalada: $_versao.',
                if (atualizacao != null && atualizacao['disponivel'] != null)
                  disponivel
                      ? 'A versão ${atualizacao['versao']} está disponível.'
                      : 'O servidor está na versão mais recente.',
                if (_etapaAtualizacao != null) _etapaAtualizacao!,
              ].join(' '),
              idLayout: 'Texto.painel_servidor.versao',
            ),
            if (!_servidorWindows) ..._atualizacaoDocker(cores, atualizacao),
            lin(
              [
                if (disponivel && _servidorWindows)
                  Botao(
                    'Atualizar para ${atualizacao!['versao']}',
                    icone: Icons.system_update_alt,
                    idLayout: 'Botao.painel_servidor.atualizar',
                    desabilitado: !livre,
                    aoClicar: _atualizar,
                  )
                else
                  Botao.contorno(
                    'Procurar atualização',
                    icone: Icons.update,
                    idLayout: 'Botao.painel_servidor.procurarAtualizacao',
                    desabilitado: !livre,
                    aoClicar: _procurarAtualizacao,
                  ),
                if (disponivel &&
                    !_servidorWindows &&
                    atualizacao?['comandos'] is List)
                  Botao.contorno(
                    'Copiar comandos',
                    icone: Icons.content_copy,
                    idLayout: 'Botao.painel_servidor.copiarComandosAtualizacao',
                    aoClicar: () => _copiarComandosAtualizacao(atualizacao!),
                  ),
              ],
              quebra: true,
              idLayout: 'Grupo.painel_servidor.lin.atualizacao',
            ),
          ]),
      ],
      justa: true,
      cruzado: CrossAxisAlignment.stretch,
      idLayout: 'Grupo.painel_servidor.col.configuracoes',
    );
  }

  // ------------------------------------------------------------------------------------------
  // Dispositivos
  // ------------------------------------------------------------------------------------------

  Future<void> _abrirDispositivos() async {
    if (_janelaDispositivos != null) return;
    final tela = MediaQuery.sizeOf(context);
    final largura = math.min(
      TamanhosPainelServidor.dispositivos.largura!,
      tela.width - 96,
    );
    final altura = math.min(
      TamanhosPainelServidor.dispositivos.altura!,
      math.max(240.0, tela.height - 320),
    );
    final dialogo = Dialogo(
      idLayout: 'Janela.painel_servidor.dispositivos',
      largura: largura,
      titulo: (janela) => _tituloComX(janela, [
        textoTitulo('Dispositivos'),
        Tx(
          _contagem(),
          tam: Letra.apoio,
          cor: Theme.of(context).colorScheme.onSurfaceVariant,
          idLayout: 'Texto.painel_servidor.dispositivos.total',
        ),
      ]),
      conteudo: (_) => _listaDispositivos(altura),
    );
    _janelaDispositivos = dialogo;
    try {
      await _janela(dialogo);
    } finally {
      _janelaDispositivos = null;
    }
  }

  String _contagem() {
    final total = _computadores.length;
    final conectados = _computadores.where((pc) => pc.conectado).length;
    return '$conectados ${conectados == 1 ? 'conectado' : 'conectados'} · '
        '$total ${total == 1 ? 'cadastrado' : 'cadastrados'}';
  }

  List<DispositivoServidor> _filtrados() {
    final termo = _busca.text.trim().toLowerCase();
    final lista = [..._computadores]
      ..sort((a, b) {
        final p = a.prioridade.compareTo(b.prioridade);
        return p != 0
            ? p
            : a.nome.toLowerCase().compareTo(b.nome.toLowerCase());
      });
    if (termo.isEmpty) return lista;
    return [
      for (final pc in lista)
        if ([
          pc.nome,
          pc.ip,
          pc.ultimoOperador,
          pc.versao,
          pc.sistema,
          pc.estado,
        ].any((campo) => campo.toLowerCase().contains(termo)))
          pc,
    ];
  }

  Widget _listaDispositivos(double altura) {
    final cores = Theme.of(context).colorScheme;
    final lista = _filtrados();
    Widget cabecalho(String texto, int flex, String id) => Expanded(
      flex: flex,
      child: Tx(
        texto,
        tam: Letra.cabecalhoDaTabela,
        peso: FontWeight.w600,
        cor: cores.onSurfaceVariant,
        idLayout: 'Texto.painel_servidor.dispositivos.coluna.$id',
      ),
    );
    return col(
      [
        lin([
          CampoTexto(
            idLayout: 'Campo.painel_servidor.pesquisarDispositivo',
            controle: _busca,
            rotulo: 'Pesquisar por nome, IP ou usuário',
            largura: TamanhosPainelServidor.pesquisarDispositivo.largura,
            altura: TamanhosPainelServidor.pesquisarDispositivo.altura,
            iconePrefixo: const Icon(Icons.search),
            focoInicial: true,
            aoMudar: (_) => _janelaDispositivos?.atualizar(),
          ),
          Expanded(
            child: Align(
              alignment: Alignment.centerRight,
              child: Marcar(
                rotulo: 'Pedir aprovação para novos computadores',
                filhoRotulo: const Flexible(
                  child: Tx(
                    'Pedir aprovação para novos computadores',
                    linhas: 2,
                    idLayout: 'Texto.painel_servidor.aprovacao',
                  ),
                ),
                valor: _aprovar,
                idLayout: 'Marcar.painel_servidor.aprovacao',
                desabilitado: _ocupado != null || !_emExecucao,
                dica: 'Computadores novos só entram depois de aprovados aqui.',
                aoMudar: (v) => _alterar<Object?>('Salvando…', 'aprovacao', {
                  'ativa': v == true,
                }),
              ),
            ),
          ),
        ], idLayout: 'Grupo.painel_servidor.lin.filtroDispositivos'),
        // Mesmas colunas e espaços das linhas (ponto, colunas e ações), mais 1 da borda da lista.
        Ct(
          padding: const EdgeInsets.symmetric(horizontal: 13),
          altura: Medida.cabecalhoDaTabela,
          cor: cores.surfaceContainerHigh,
          raio: const BorderRadius.vertical(top: Radius.circular(10)),
          child: lin(
            [
              const SizedBox(width: 10),
              const SizedBox(width: 6),
              cabecalho('Computador', 3, 'computador'),
              cabecalho('Situação', 3, 'situacao'),
              cabecalho('Último usuário', 2, 'usuario'),
              cabecalho('Baiacu e Windows', 3, 'versao'),
              const SizedBox(width: 2 * Medida.botaoDaLinha + 4),
            ],
            espaco: 8,
            idLayout: 'Grupo.painel_servidor.lin.cabecalhoDispositivos',
          ),
        ),
        Ct(
          altura: altura,
          borda: Border.all(color: cores.outlineVariant),
          raio: const BorderRadius.vertical(bottom: Radius.circular(10)),
          child: lista.isEmpty
              ? Center(
                  child: Tx(
                    _computadores.isEmpty
                        ? 'Nenhum computador se conectou ainda.'
                        : 'Nenhum computador corresponde à pesquisa.',
                    cor: cores.onSurfaceVariant,
                    idLayout: 'Texto.painel_servidor.dispositivos.vazio',
                  ),
                )
              : ListView.builder(
                  itemExtent: TamanhosPainelServidor.linhaDispositivo.altura,
                  itemCount: lista.length,
                  itemBuilder: (_, i) =>
                      _linhaDispositivo(lista[i], cores, i.isOdd),
                ),
        ),
      ],
      espaco: 12,
      cruzado: CrossAxisAlignment.stretch,
      idLayout: 'Grupo.painel_servidor.col.dispositivos',
    );
  }

  static String _data(int segundos) {
    if (segundos <= 0) return '—';
    final d = DateTime.fromMillisecondsSinceEpoch(segundos * 1000);
    String dois(int n) => n.toString().padLeft(2, '0');
    return '${dois(d.day)}/${dois(d.month)}/${dois(d.year % 100)} ${dois(d.hour)}:${dois(d.minute)}';
  }

  Widget _linhaDispositivo(
    DispositivoServidor pc,
    ColorScheme cores,
    bool listrada,
  ) {
    final cor = switch (pc) {
      _ when pc.conectado => CoresPainel.conectado,
      _ when pc.pendente => corAvisoServidor,
      _ when pc.bloqueado => cores.error,
      _ => cores.onSurfaceVariant,
    };
    // Um botão só, sempre no mesmo lugar: o ícone mostra a situação (certinho = liberado,
    // bloqueio = bloqueado, ampulheta = aguardando aprovação) e o clique faz a troca.
    final (
      IconData iconeSituacao,
      Color corSituacao,
      String dicaSituacao,
      String acaoSituacao,
    ) = switch (pc) {
      _ when pc.bloqueado => (
        Icons.block,
        cores.error,
        'Bloqueado. Clique para liberar.',
        'liberar',
      ),
      _ when pc.pendente => (
        Icons.hourglass_top,
        corAvisoServidor,
        'Aguardando aprovação. Clique para aprovar.',
        'liberar',
      ),
      _ => (
        Icons.check_circle_outline,
        CoresPainel.conectado,
        'Liberado. Clique para bloquear.',
        'bloquear',
      ),
    };
    final livre = _ocupado == null;
    Widget celula(
      int flex,
      String linha1,
      String linha2,
      String id, {
      Color? cor,
      FontWeight? peso,
    }) => Expanded(
      flex: flex,
      child: col(
        [
          Tx(
            linha1,
            peso: peso,
            cor: cor,
            linhas: 1,
            corte: TextOverflow.ellipsis,
            dica: linha1,
            idLayout: 'Texto.painel_servidor.dispositivo.$id',
          ),
          if (linha2.isNotEmpty)
            Tx(
              linha2,
              tam: Letra.apoio,
              cor: cores.onSurfaceVariant,
              linhas: 1,
              corte: TextOverflow.ellipsis,
              dica: linha2,
              idLayout: 'Texto.painel_servidor.dispositivo.$id.apoio',
            ),
        ],
        espaco: 2,
        justa: true,
        principal: MainAxisAlignment.center,
        idLayout: 'Grupo.painel_servidor.dispositivo.$id',
      ),
    );
    return Ct(
      padding: const EdgeInsets.symmetric(horizontal: 12),
      cor: listrada ? cores.surfaceContainerLowest : null,
      child: lin(
        [
          Ct(largura: 10, altura: 10, forma: BoxShape.circle, cor: cor),
          const SizedBox(width: 6),
          celula(
            3,
            pc.nome,
            pc.ip.isEmpty ? '' : 'IP ${pc.ip}',
            'nome',
            peso: FontWeight.w600,
          ),
          celula(
            3,
            [pc.estado, if (pc.ping case final String ping) ping].join(' · '),
            pc.conectado
                ? 'Desde ${_data(pc.ultimoAcesso)}'
                : 'Último acesso ${_data(pc.ultimoAcesso)}',
            'situacao',
            cor: cor,
          ),
          celula(
            2,
            pc.ultimoOperador.isEmpty ? '—' : pc.ultimoOperador,
            '',
            'usuario',
          ),
          celula(
            3,
            pc.versao.isEmpty ? 'Baiacu —' : 'Baiacu ${pc.versao}',
            pc.sistema,
            'versao',
          ),
          lin(
            [
              BotaoIcone(
                iconeSituacao,
                dica: dicaSituacao,
                cor: corSituacao,
                largura: Medida.botaoDaLinha,
                altura: Medida.botaoDaLinha,
                tamanho: Medida.iconeDaLinha,
                estilo: estiloBotaoDaLinha,
                desabilitado: !livre,
                idLayout: 'Botao.painel_servidor.dispositivo.situacao',
                aoClicar: () => _alterarComputador(acaoSituacao, pc),
              ),
              BotaoIcone(
                Icones.excluir,
                dica: 'Excluir',
                cor: cores.error,
                largura: Medida.botaoDaLinha,
                altura: Medida.botaoDaLinha,
                tamanho: Medida.iconeDaLinha,
                estilo: estiloBotaoDaLinha,
                desabilitado: !livre,
                idLayout: 'Botao.painel_servidor.dispositivo.excluir',
                aoClicar: () => _alterarComputador('excluir', pc),
              ),
            ],
            espaco: 4,
            idLayout: 'Grupo.painel_servidor.lin.acoesDispositivo',
          ),
        ],
        espaco: 8,
        idLayout: 'Grupo.painel_servidor.lin.dispositivo',
      ),
    );
  }
}

/// Mesmo laranja dos avisos do programa.
final corAvisoServidor = Colors.orange.shade800;

/// A faixa do aviso no topo do login do painel: ✓ na cor do tema para o que deu certo (backup
/// restaurado, MASTER redefinido); o aviso do que aconteceu (a conexão caiu, a página recarregou)
/// na faixa laranja das outras faixas de aviso do painel, com o ícone de informação. Cada tipo tem
/// os seus ids: o editor de layout ajusta as cores de cada um.
class FaixaAvisoLogin extends StatelessWidget {
  const FaixaAvisoLogin({super.key, required this.texto, required this.feito});

  final String texto;
  final bool feito;

  @override
  Widget build(BuildContext context) {
    final cores = Theme.of(context).colorScheme;
    final tipo = feito ? 'feito' : 'atencao';
    final frente = feito ? cores.onSecondaryContainer : CoresPainel.avisoTexto;
    return Ct(
      idLayout: 'Faixa.painel_servidor.login.aviso.$tipo',
      largura: TamanhosPainelServidor.configuracao.largura,
      cor: feito ? cores.secondaryContainer : CoresPainel.avisoFundo,
      raio: BorderRadius.circular(10),
      padding: const EdgeInsets.fromLTRB(16, 10, 16, 10),
      child: lin([
        Ico(
          feito ? Icons.check_circle_outline : Icons.info_outline,
          idLayout: 'Icone.painel_servidor.login.aviso.$tipo',
          cor: feito ? frente : CoresPainel.avisoIcone,
          tamanho: 20,
        ),
        Expanded(
          child: Tx(
            texto,
            cor: frente,
            idLayout: 'Texto.painel_servidor.login.aviso.$tipo',
          ),
        ),
      ], idLayout: 'Grupo.painel_servidor.lin.avisoLogin.$tipo'),
    );
  }
}

/// Cores do painel sobre fundo claro (as do mapa, em CoresMapa, são para o fundo escuro).
abstract final class CoresPainel {
  /// Conectado e liberado: verde firme, legível no fundo claro.
  static const conectado = Color(0xFF2E7D32);

  /// Faixa "escolha ou crie o database": laranja bem claro, texto e ícone em laranja escuro.
  static const avisoFundo = Color(0xFFFFEBD6);
  static const avisoTexto = Color(0xFF7A3B00);
  static const avisoIcone = Color(0xFFE65100);
  static const avisoBotao = Color(0xFFF57C00);
}
