import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart'
    show HardwareKeyboard, KeyDownEvent, KeyEvent, LogicalKeyboardKey;

import '../app/dialogo.dart';
import '../nucleo.dart' show Nucleo;
import '../canal_nucleo.dart';
import '../diagnostico.dart';
import '../editor_layout.dart'
    show ElementoLayoutGenerico, ajusteLayout, editorLayoutAtivo;
import '../kit/campo.dart';
import '../kit/flet.dart';
import 'acesso.dart'
    show LoginBaiacu, MarcaClienteServidor, Usuario, cartaoAcesso;
import 'botao_modo.dart';
import 'canal_servidor.dart';
import 'perfil_servidor.dart';
import 'nucleo_servidor.dart';

enum _Rota {
  remota1('Remota 1', 'Nome da conexão remota 1'),
  remota2('Remota 2', 'Nome da conexão remota 2'),
  wts('WTS', 'Nome da conexão WTS');

  const _Rota(this.rotulo, this.rotuloDoNome);

  /// Nome que a conexão tem até o usuário dar outro.
  final String rotulo;

  /// Rótulo do campo em que o usuário dá nome à conexão.
  final String rotuloDoNome;
}

/// Nomes de conexão mais longos que isto não cabem na lista de tipos de conexão.
const _nomeConexaoMax = 30;

/// Configuração da conexão e autenticação no servidor do Baiacu.
class AcessoServidor extends StatefulWidget {
  const AcessoServidor({
    super.key,
    required this.aoVoltar,
    this.podeVoltar,
    this.versao,
    this.salvarPerfil = false,
    this.conectar = NucleoServidor.conectar,
    this.abrirWts = abrirConexaoWts,
    this.testarWts = testarConexaoWts,
    this.aoEntrar,
    this.aoPerderSessao,
  });
  final VoidCallback aoVoltar;
  final Future<bool> Function()? podeVoltar;
  final String? versao;
  final bool salvarPerfil;
  final Future<ConexaoServidor> Function(String, String, String) conectar;
  final Future<void> Function(String, String, String) abrirWts;
  final Future<void> Function(String) testarWts;
  final Future<void> Function(Usuario, Future<void> Function())? aoEntrar;
  final VoidCallback? aoPerderSessao;

  @override
  State<AcessoServidor> createState() => _AcessoServidorState();
}

class _AcessoServidorState extends State<AcessoServidor> {
  final _remota1 = TextEditingController();
  final _portaRemota1 = TextEditingController(text: '8443');
  final _remota2 = TextEditingController();
  final _portaRemota2 = TextEditingController(text: '8443');
  final _wts = TextEditingController();
  final _usuarioWts = TextEditingController();
  final _senhaWts = TextEditingController();
  final _codigo = TextEditingController();
  final _nomePerfil = TextEditingController();

  /// Nome de cada conexão do perfil (o que aparece em Tipo de conexão).
  final _nomesRota = {
    for (final rota in _Rota.values)
      rota: TextEditingController(text: rota.rotulo),
  };
  final _seletorPerfil = Suspensa();
  final _seletorTipo = Suspensa();

  /// Cópia da lista de perfis para o cartão de acesso que fica no fundo enquanto as
  /// configurações estão abertas por cima: a mesma lista em dois lugares disputaria o foco.
  final _seletorPerfilFundo = Suspensa();
  _Rota? _rotaSelecionada;
  final _id = CanalServidor.gerarIdentificador();
  ConexaoServidor? _canal;
  String _mensagem = '';
  bool _ocupado = false;
  String? _base;
  bool _saindo = false;
  final _habilitadas = <_Rota>{};
  bool _wtsExpandido = false;
  bool _pedindoConta = false;
  bool _configuracoes = false;
  bool _editando = false;
  bool _falhaNosPerfis = false;
  String _perfilId = 'padrao';
  Map<String, Map<String, String>> _perfis = {
    'padrao': {'nome': 'Perfil padrão'},
  };
  final _resultados = <_Rota, (bool, String)>{};
  Timer? _atualizarStatus;
  int _versaoTeste = 0;
  bool _testando = false;
  _Rota? _rotaEmTeste;

  bool get _noAcesso => !_configuracoes && !_pedindoConta && !_saindo;

  @override
  void initState() {
    super.initState();
    Diagnostico.ativarCliente();
    Diagnostico.registrar('acesso', 'cliente', 'aberto');
    HardwareKeyboard.instance.addHandler(_tecla);
    _carregarPerfil(_perfis[_perfilId]!);
    _sincronizarPerfis();
    if (widget.salvarPerfil) {
      _ocupado = true;
      unawaited(_lerPerfil());
    } else {
      _acompanharStatus();
    }
  }

  Future<void> _lerPerfil() async {
    try {
      final perfis = await PerfilServidor.lerPerfis();
      // A tela abre com o perfil e o tipo de conexão usados da última vez.
      final escolha = await PerfilServidor.lerUltimaEscolha();
      if (!mounted || _saindo) return;
      setState(() {
        _perfis = perfis;
        if (escolha['perfil'] case final id? when perfis.containsKey(id)) {
          _perfilId = id;
        }
        _carregarPerfilDisponivel();
        _usarRota(escolha['rota']);
      });
    } catch (_) {
      Diagnostico.registrar('perfil', 'ler', 'falhou');
      if (mounted) {
        setState(() {
          _falhaNosPerfis = true;
          _mensagem = 'Não foi possível ler os perfis deste computador.';
        });
      }
    } finally {
      if (mounted) {
        setState(() => _ocupado = false);
        _acompanharStatus();
      }
    }
  }

  void _carregarPerfil(Map<String, String> perfil) {
    _nomePerfil.text = perfil['nome'] ?? '';
    _codigo.text = perfil['codigo'] ?? '';
    _usuarioWts.text = perfil['usuarioWts'] ?? '';
    _senhaWts.text = perfil['senhaWts'] ?? '';
    _wts.text = perfil['wts'] ?? '';
    for (final rota in _Rota.values) {
      final nome = perfil['nome.${rota.name}']?.trim() ?? '';
      _nomesRota[rota]!.text = nome.isEmpty ? rota.rotulo : nome;
    }
    _wtsExpandido = false;
    _resultados.clear();
    _habilitadas.clear();
    _carregarRemota(perfil, _Rota.remota1);
    _carregarRemota(perfil, _Rota.remota2);
    if (perfil['usa.wts'] == '1') _habilitadas.add(_Rota.wts);
    _sincronizarTipos();
  }

  void _carregarRemota(Map<String, String> perfil, _Rota rota) {
    _destino(rota).text = perfil[rota.name] ?? '';
    _campoPorta(rota).text = perfil['porta.${rota.name}'] ?? '8443';
    // Num perfil novo, só a Remota 1 vem marcada.
    final ativa = perfil['usa.${rota.name}'];
    if (ativa == '1' || (ativa == null && rota == _Rota.remota1)) {
      _habilitadas.add(rota);
    }
  }

  /// Nome da conexão dado pelo usuário (sem ele, o padrão: Remota 1, Remota 2, WTS).
  String _nome(_Rota rota) {
    final nome = _nomesRota[rota]!.text.trim();
    return nome.isEmpty ? rota.rotulo : nome;
  }

  void _sincronizarTipos() {
    final rotas = _Rota.values.where(_habilitadas.contains);
    _seletorTipo.opcoes = [
      for (final rota in rotas) Opcao(rota.name, _nome(rota)),
    ];
    if (!_habilitadas.contains(_rotaSelecionada)) {
      _rotaSelecionada = rotas.firstOrNull;
    }
    _seletorTipo.por(_rotaSelecionada?.name);
    _seletorTipo.avisar();
  }

  /// Seleciona o tipo de conexão guardado, se ele estiver habilitado no perfil.
  void _usarRota(String? nome) {
    final rota = _Rota.values.where((rota) => rota.name == nome).firstOrNull;
    if (rota == null || !_habilitadas.contains(rota)) return;
    _rotaSelecionada = rota;
    _seletorTipo.por(rota.name);
    _seletorTipo.avisar();
  }

  /// Guarda o perfil e o tipo de conexão que acabaram de funcionar.
  void _lembrar(_Rota rota) {
    if (!widget.salvarPerfil) return;
    unawaited(
      PerfilServidor.salvarUltimaEscolha(
        cliente: true,
        perfil: _perfilId,
        rota: rota.name,
      ),
    );
  }

  void _selecionarTipo(String? id) {
    final rota = _Rota.values.where((rota) => rota.name == id).firstOrNull;
    if (rota == null ||
        rota == _rotaSelecionada ||
        !_habilitadas.contains(rota)) {
      return;
    }
    _pararStatus();
    setState(() {
      _rotaSelecionada = rota;
      _seletorTipo.por(rota.name);
      _seletorTipo.avisar();
      _mensagem = '';
    });
    _acompanharStatus();
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_tecla);
    _atualizarStatus?.cancel();
    _canal?.fechar();
    _seletorPerfil.dispose();
    _seletorPerfilFundo.dispose();
    _seletorTipo.dispose();
    for (final c in [
      _remota1,
      _portaRemota1,
      _remota2,
      _portaRemota2,
      _wts,
      _usuarioWts,
      _senhaWts,
      _codigo,
      _nomePerfil,
      ..._nomesRota.values,
    ]) {
      c.dispose();
    }
    super.dispose();
  }

  Future<void> _acao(Future<void> Function() executar) async {
    if (_ocupado) return;
    setState(() {
      _ocupado = true;
      _mensagem = '';
    });
    try {
      await executar();
    } on ErroNucleo catch (erro) {
      Diagnostico.registrar('acesso', 'acao', 'falhou', resultado: erro.tipo);
      _avisar(erro.msg);
    } catch (erro) {
      Diagnostico.registrar(
        'acesso',
        'acao',
        'falhou',
        resultado: erro.runtimeType.toString(),
      );
      _avisar(
        'Não foi possível concluir. Confira o servidor e os dados do perfil.',
      );
    } finally {
      if (mounted) {
        setState(() => _ocupado = false);
      }
    }
  }

  void _avisar(String mensagem) {
    if (mounted) setState(() => _mensagem = mensagem);
  }

  TextEditingController _destino(_Rota rota) => switch (rota) {
    _Rota.remota1 => _remota1,
    _Rota.remota2 => _remota2,
    _Rota.wts => _wts,
  };

  TextEditingController _campoPorta(_Rota rota) =>
      rota == _Rota.remota1 ? _portaRemota1 : _portaRemota2;

  String _codigoRemoto() {
    final codigo = _codigo.text.trim();
    if (codigo.isEmpty) {
      throw ErroNucleo(
        'CodigoAusente',
        'Informe o código de acesso em Configurações.',
      );
    }
    return codigo;
  }

  Uri _enderecoBaiacu(_Rota rota) {
    final endereco = _destino(rota).text.trim();
    if (endereco.isEmpty) {
      throw ErroNucleo(
        'EnderecoInvalido',
        'Informe o endereço do servidor em ${_nome(rota)}.',
      );
    }
    final uri = destinoRemoto(endereco);
    final porta = int.tryParse(_campoPorta(rota).text.trim());
    if (porta == null || porta < 1 || porta > 65535) {
      throw ErroNucleo(
        'PortaInvalida',
        'Informe uma porta entre 1 e 65535 para ${_nome(rota)}.',
      );
    }
    return uri.replace(port: porta);
  }

  Future<void> _conectar() => _acao(() async {
    final rota = _rotaSelecionada;
    if (rota == null) return;
    if (rota == _Rota.wts) {
      await widget.abrirWts(
        destinoWts(_wts.text),
        _usuarioWts.text.trim(),
        _senhaWts.text,
      );
      _lembrar(rota);
      _avisar('Área de Trabalho Remota aberta.');
      return;
    }
    final tempo = Stopwatch()..start();
    ConexaoServidor? canal;
    try {
      canal = await _conectarRemota(rota);
      final identidade = await _identidade(canal);
      Diagnostico.registrar(
        'acesso',
        rota.name,
        'conectado',
        tempoUs: tempo.elapsedMicroseconds,
      );
      if (mounted && !_saindo) {
        _pararStatus();
        setState(() {
          _base = identidade['base'] as String;
          _pedindoConta = true;
        });
      }
    } catch (erro) {
      _registrarFalha(rota, tempo, erro);
      rethrow;
    } finally {
      canal?.fechar();
    }
  });

  Future<ConexaoServidor> _conectarRemota(_Rota rota) async {
    final codigo = _codigoRemoto();
    final endereco = _enderecoBaiacu(rota);
    return widget.conectar(endereco.toString(), codigo, _id);
  }

  void _registrarFalha(_Rota rota, Stopwatch tempo, Object erro) {
    Diagnostico.registrar(
      'acesso',
      rota.name,
      'falhou',
      tempoUs: tempo.elapsedMicroseconds,
      resultado: erro is ErroNucleo ? erro.tipo : erro.runtimeType.toString(),
    );
  }

  void _limparSessao() {
    _pedindoConta = false;
    _base = null;
  }

  void _sincronizarPerfis() {
    _seletorPerfil.opcoes = [
      for (final e in _perfis.entries)
        Opcao(e.key, e.value['nome'] ?? 'Perfil'),
    ];
    _seletorPerfil.por(_perfilId);
    _seletorPerfil.avisar();
  }

  void _carregarPerfilDisponivel() {
    if (!_perfis.containsKey(_perfilId)) {
      _perfilId = _perfis.keys.firstOrNull ?? '';
    }
    _carregarPerfil(_perfis[_perfilId] ?? const {'usa.remota1': '0'});
    _sincronizarPerfis();
  }

  void _selecionarPerfil(String id) {
    if (_perfilId == id) return;
    _pararStatus();
    setState(() {
      _limparSessao();
      _perfilId = id;
      _mensagem = '';
      _carregarPerfil(_perfis[id]!);
      _sincronizarPerfis();
    });
    _acompanharStatus();
  }

  void _trocarPagina(bool configuracoes) {
    if (_configuracoes == configuracoes) return;
    _pararStatus();
    setState(() {
      _configuracoes = configuracoes;
      _mensagem = '';
      if (!configuracoes && _editando) {
        _carregarPerfilDisponivel();
      }
      _editando = false;
    });
    _acompanharStatus();
  }

  void _novoPerfil() => setState(() {
    _cancelarTeste();
    _limparSessao();
    _perfilId = CanalServidor.gerarIdentificador();
    _editando = true;
    _carregarPerfil(const {});
    _sincronizarPerfis();
    _mensagem = '';
  });

  Future<void> _salvarConfiguracoes() => _acao(() async {
    if (_falhaNosPerfis) {
      throw ErroNucleo(
        'PerfisInacessiveis',
        'Os perfis existentes estão inacessíveis. Confira os logs antes de salvar.',
      );
    }
    _cancelarTeste();
    final nome = _nomePerfil.text.trim();
    if (nome.isEmpty)
      throw ErroNucleo('PerfilSemNome', 'Informe o nome do perfil.');
    final codigo = _codigo.text.trim();
    if (codigo.startsWith(CodigoAcesso.prefixo)) CodigoAcesso.ler(codigo);
    final perfil = {
      for (final rota in _Rota.values) rota.name: _destino(rota).text.trim(),
      'nome': nome,
      'porta.remota1': _portaRemota1.text.trim(),
      'porta.remota2': _portaRemota2.text.trim(),
      'codigo': codigo,
      'usuarioWts': _usuarioWts.text.trim(),
      'senhaWts': _senhaWts.text,
      for (final rota in _Rota.values) ...{
        'usa.${rota.name}': _habilitadas.contains(rota) ? '1' : '0',
        'nome.${rota.name}': _nome(rota),
      },
    };
    final Map<String, Map<String, String>> atualizados;
    try {
      atualizados = widget.salvarPerfil
          ? await PerfilServidor.atualizarPerfil(
              _perfilId,
              perfil,
              jaExistia: _perfis.containsKey(_perfilId),
            )
          : {..._perfis, _perfilId: perfil};
    } catch (_) {
      throw ErroNucleo(
        'PerfilNaoSalvo',
        'Não foi possível salvar o perfil neste computador.',
      );
    }
    if (!mounted || _saindo) return;
    Diagnostico.registrar('perfil', 'salvar', 'concluido');
    setState(() {
      _perfis = atualizados;
      _sincronizarPerfis();
      _carregarPerfil(perfil);
      _editando = false;
    });
    unawaited(_testarRotas(_habilitadas.toList()));
  });

  Future<void> _excluirPerfil() => _acao(() async {
    final id = _perfilId;
    final perfil = _perfis[id];
    final nome = perfil?['nome'] ?? _nomePerfil.text.trim();
    final mensagem = perfil == null
        ? 'Descartar este novo perfil de conexão?'
        : 'Excluir o perfil de conexão “$nome”?';
    final dialogo = Dialogo(
      idLayout: 'Janela.acesso_servidor.excluirPerfil',
      titulo: (_) => textoTitulo('Excluir perfil'),
      conteudo: (_) =>
          Tx(mensagem, idLayout: 'Texto.acesso_servidor.confirmarExclusao'),
      acoes: (janela) => [
        Botao.texto(
          'Cancelar',
          idLayout: 'Botao.acesso_servidor.cancelarExclusao',
          aoClicar: () => Navigator.of(janela).pop(false),
        ),
        Botao(
          'Excluir',
          idLayout: 'Botao.acesso_servidor.confirmarExclusao',
          fundo: Theme.of(janela).colorScheme.error,
          cor: Theme.of(janela).colorScheme.onError,
          aoClicar: () => Navigator.of(janela).pop(true),
        ),
      ],
    );
    final bool? aceitou;
    try {
      aceitou = await showDialog<bool>(
        context: context,
        builder: (_) => Dialog(
          backgroundColor: Colors.transparent,
          child: CartaoDialogo(dialogo),
        ),
      );
    } finally {
      dialogo.dispose();
    }
    if (aceitou != true || !mounted || _saindo) return;
    _cancelarTeste();
    final Map<String, Map<String, String>> atualizados;
    try {
      atualizados = widget.salvarPerfil && perfil != null
          ? await PerfilServidor.atualizarPerfil(id, null, jaExistia: true)
          : ({..._perfis}..remove(id));
    } catch (_) {
      throw ErroNucleo(
        'PerfilNaoExcluido',
        'Não foi possível excluir o perfil neste computador.',
      );
    }
    if (!mounted || _saindo) return;
    Diagnostico.registrar('perfil', 'excluir', 'concluido');
    setState(() {
      _perfis = atualizados;
      _editando = false;
      _carregarPerfilDisponivel();
    });
  });

  /// Descarta o teste em andamento; quem chama redesenha a tela.
  void _cancelarTeste() {
    _versaoTeste++;
    _testando = false;
    _rotaEmTeste = null;
  }

  void _pararStatus() {
    _atualizarStatus?.cancel();
    _cancelarTeste();
  }

  void _acompanharStatus({bool verificarAgora = true}) {
    final rota = _rotaSelecionada;
    if (!_noAcesso || _falhaNosPerfis || rota == null) return;
    _atualizarStatus?.cancel();
    if (verificarAgora) unawaited(_testarRotas([rota]));
    _atualizarStatus = Timer.periodic(const Duration(seconds: 10), (_) {
      if (_noAcesso && !_ocupado) unawaited(_testarRotas([rota]));
    });
  }

  Future<void> _testarRotas(List<_Rota> rotas) async {
    if (_testando || rotas.isEmpty) return;
    _testando = true;
    final teste = ++_versaoTeste;
    final resultados = await Future.wait(rotas.map(_verificarRota));
    if (!mounted || _saindo || teste != _versaoTeste) return;
    setState(() {
      _testando = false;
      _rotaEmTeste = null;
      for (var i = 0; i < rotas.length; i++) {
        _resultados[rotas[i]] = resultados[i];
      }
    });
  }

  /// Teste pedido pelo clique no ícone da rota. Não trava a tela: os outros controles
  /// continuam livres e o resultado aparece no próprio ícone.
  void _testarRota(_Rota rota) {
    if (_ocupado || _rotaEmTeste != null) return;
    _cancelarTeste();
    setState(() => _rotaEmTeste = rota);
    unawaited(_testarRotas([rota]));
  }

  Future<void> _desconectar() async {
    final canal = _canal;
    _canal = null;
    Nucleo.servidor = null;
    Nucleo.baseServidor = null;
    if (canal != null) {
      try {
        await canal.chamar<Object?>('sair').timeout(const Duration(seconds: 2));
      } catch (_) {
        // O transporte é encerrado mesmo se o servidor já estiver indisponível.
      } finally {
        canal.fechar();
      }
    }
    if (mounted) {
      setState(_limparSessao);
      _acompanharStatus();
    }
  }

  Future<void> _autenticar(
    String login,
    String senha,
    Future<void> Function(Usuario) comemorar,
  ) => _acao(() async {
    final rota = _rotaSelecionada!;
    final tempo = Stopwatch()..start();
    ConexaoServidor? canal;
    var autenticado = false;
    try {
      canal = await _conectarRemota(rota);
      final identidade = await _identidade(canal);
      final acesso = await canal.chamar<Map<String, dynamic>>('entrar', {
        'login': login.trim(),
        'senha': senha,
      });
      autenticado = true;
      if (!mounted || _saindo) return;
      final usuario = Usuario.deJson(acesso['usuario'] as Map<String, dynamic>);
      // A preferência da animação é de cada usuário deste servidor.
      Nucleo.baseServidor = identidade['base'] as String;
      Nucleo.recursosServidor = {...?(identidade['recursos'] as List?)?.cast<String>()};
      // Login aceito: o baiacu comemora, como no modo normal, antes de abrir o programa.
      await comemorar(usuario);
      if (!mounted || _saindo) return;
      await _ativarCanal(canal, usuario);
      _lembrar(rota);
      Diagnostico.registrar(
        'acesso',
        rota.name,
        'concluida',
        tempoUs: tempo.elapsedMicroseconds,
      );
    } catch (bruto, pilha) {
      // Um `.wait` que falhou embrulha o erro do núcleo: a mensagem dele é a que serve.
      final erro = desembrulhar(bruto);
      _registrarFalha(rota, tempo, erro);
      if (autenticado && erro is! ErroNucleo) {
        // A mensagem manda conferir o log: ele precisa dizer o que aconteceu.
        if (canal case final NucleoServidor nucleo) {
          await _registrarErroAoAbrir(nucleo, erro, pilha);
        }
        throw ErroNucleo(
          'FalhaAoAbrirAplicativo',
          'O servidor aceitou o login, mas houve uma falha ao abrir o Baiacu. Confira os logs do cliente.',
        );
      }
      if (!identical(erro, bruto)) Error.throwWithStackTrace(erro, pilha);
      rethrow;
    } finally {
      if (canal != null && _canal != canal) {
        try {
          if (autenticado) {
            await canal
                .chamar<Object?>('sair')
                .timeout(const Duration(seconds: 2));
          }
        } catch (_) {
          // O transporte pode ter caído antes da resposta.
        } finally {
          canal.fechar();
        }
      }
    }
  });

  /// O erro que impediu o programa de abrir depois do login, no log do servidor (o deste
  /// computador, no modo cliente). Vai pelo próprio canal: a sessão ainda está aberta.
  Future<void> _registrarErroAoAbrir(
    NucleoServidor canal,
    Object erro,
    StackTrace pilha,
  ) async {
    try {
      await canal.rpc<Object?>('registro.registrar', {
        'nome': 'app',
        'nivel': 'error',
        'msg': 'Falha ao abrir o Baiacu depois do login: $erro\n$pilha',
      }).timeout(const Duration(seconds: 2));
    } catch (_) {
      // Sem o log, a tela ainda mostra a falha.
    }
  }

  Future<Map<String, dynamic>> _identidade(ConexaoServidor canal) async {
    final identidade = await canal.chamar<Map<String, dynamic>>('identidade');
    if (identidade['protocolo'] != 1 ||
        identidade['base'] is! String ||
        (_base != null && _base != identidade['base'])) {
      throw ErroNucleo(
        'BaseDiferente',
        'O endereço aponta para outra base ou versão do servidor.',
      );
    }
    if (identidade['aplicativo'] != true) {
      throw ErroNucleo(
        'ServidorIncompativel',
        'Este servidor não oferece o aplicativo completo. Use um Baiacu Server atualizado com base cifrada ou acesse pelo WTS.',
      );
    }
    return identidade;
  }

  Future<(bool, String)> _verificarRota(_Rota rota) async {
    final tempo = Stopwatch()..start();
    ConexaoServidor? canal;
    var sucesso = false;
    var estado = 'ok';
    String resultado;
    try {
      if (rota == _Rota.wts) {
        await widget.testarWts(destinoWts(_wts.text));
        resultado =
            'A porta do WTS respondeu. A conta é verificada ao abrir a Área de Trabalho Remota.';
      } else {
        canal = await _conectarRemota(rota);
        await _identidade(canal).timeout(const Duration(seconds: 3));
        resultado = 'Conexão com o Baiacu Server confirmada.';
      }
      sucesso = true;
    } on ErroNucleo catch (erro) {
      resultado = erro.msg;
      estado = erro.tipo;
    } catch (_) {
      estado = 'falha';
      resultado = rota == _Rota.wts
          ? 'Falha na conexão. Confira o endereço do servidor WTS.'
          : 'Falha na conexão. Confira o endereço e o certificado do servidor.';
    } finally {
      canal?.fechar();
    }
    Diagnostico.registrar(
      'acesso',
      rota.name,
      'verificacao',
      tempoUs: tempo.elapsedMicroseconds,
      resultado: estado,
    );
    return (sucesso, resultado);
  }

  Future<void> _ativarCanal(ConexaoServidor canal, Usuario usuario) async {
    if (canal is! NucleoServidor) {
      throw StateError('Transporte do aplicativo indisponível.');
    }
    final entrar = widget.aoEntrar;
    if (entrar == null) {
      throw ErroNucleo(
        'ServidorIndisponivel',
        'O acesso ao servidor não está disponível nesta janela.',
      );
    }
    _canal = canal;
    Nucleo.servidor = canal;
    try {
      await entrar(usuario, _desconectar);
    } catch (_) {
      Nucleo.servidor = null;
      Nucleo.baseServidor = null;
      _canal = null;
      rethrow;
    }
    unawaited(canal.fim.then((_) => _aoCair(canal)));
  }

  void _aoCair(ConexaoServidor encerrado) {
    if (!mounted || _saindo || _canal != encerrado) return;
    final rota = _rotaSelecionada;
    Diagnostico.registrar('acesso', rota?.name ?? 'servidor', 'interrompida');
    setState(() {
      _canal = null;
      Nucleo.servidor = null;
      Nucleo.baseServidor = null;
      _limparSessao();
      if (rota != null) {
        _resultados[rota] = (false, 'A conexão com o servidor foi encerrada.');
      }
      // O motivo vem da conexão (tempo de reconexão esgotado, sessão encerrada no servidor).
      final motivo = encerrado is NucleoServidor ? encerrado.mensagemDoFim : '';
      _mensagem = motivo.isNotEmpty
          ? motivo
          : 'Servidor desconectado. Conecte novamente para continuar.';
    });
    _acompanharStatus(verificarAgora: false);
    widget.aoPerderSessao?.call();
  }

  Future<void> _voltar() async {
    if (_saindo || _ocupado) return;
    _saindo = true;
    if (await widget.podeVoltar?.call() == false || !mounted) {
      _saindo = false;
      return;
    }
    _pararStatus();
    await _desconectar();
    if (mounted) {
      _limparSessao();
      widget.aoVoltar();
    }
  }

  Widget _campo(
    String id,
    String rotulo,
    TextEditingController controle, {
    bool segredo = false,
    String? dica,
    bool inativo = false,
    double? largura,
    Widget? sufixo,
    int? maximo,
    List<_Rota> limparResultados = const [],
  }) => CampoTexto(
    idLayout: 'Campo.acesso_servidor.$id',
    rotulo: rotulo,
    controle: controle,
    senha: segredo,
    revelarSenha: segredo,
    largura: largura,
    sufixo: sufixo,
    maximo: maximo,
    ocultarContador: maximo != null,
    desabilitado: _ocupado || !_editando || inativo,
    estilo: inativo || !_editando
        ? TextStyle(color: Theme.of(context).disabledColor)
        : null,
    estiloRotulo: inativo || !_editando
        ? TextStyle(color: Theme.of(context).disabledColor)
        : null,
    aoMudar: limparResultados.isNotEmpty
        ? (_) {
            final emTeste = _rotaEmTeste != null;
            _cancelarTeste();
            if (emTeste || limparResultados.any(_resultados.containsKey)) {
              setState(() => limparResultados.forEach(_resultados.remove));
            }
          }
        : null,
    dicaMouse: dica,
  );

  Widget _iconeRota(
    IconData icone,
    String id,
    String dica,
    VoidCallback acao, {
    required bool desabilitado,
  }) => BotaoIcone(
    icone,
    idLayout: 'Botao.acesso_servidor.$id',
    dica: dica,
    largura: TamanhosAcesso.acaoRotaCliente.largura,
    altura: TamanhosAcesso.acaoRotaCliente.altura,
    tamanho: 19,
    desabilitado: desabilitado,
    aoClicar: acao,
  );

  /// Situação da rota; um clique testa a conexão na hora.
  Widget _indicadorRota(
    String id,
    _Rota rota,
    String rotulo,
    (bool, String)? resultado, {
    bool desabilitado = false,
  }) {
    final tema = Theme.of(context);
    final cor = switch (resultado?.$1) {
      true =>
        tema.brightness == Brightness.dark
            ? Colors.green.shade300
            : Colors.green.shade700,
      false => tema.colorScheme.error,
      null => tema.disabledColor,
    };
    final testando = _rotaEmTeste == rota;
    return BotaoIcone(
      Icons.wifi,
      key: ValueKey('status.$id'),
      idLayout: 'Indicador.acesso_servidor.rota.$id',
      filho: testando ? anel(tamanho: 18, traco: 2) : null,
      cor: cor,
      tamanho: 21,
      dica: desabilitado ? rotulo : '$rotulo\nClique para testar a conexão.',
      largura: TamanhosAcesso.acaoRotaCliente.largura,
      altura: TamanhosAcesso.acaoRotaCliente.altura,
      desabilitado: desabilitado || _ocupado || testando,
      aoClicar: () => _testarRota(rota),
    );
  }

  /// Recuo das linhas sem caixa de marcar: os campos ficam nas mesmas colunas das conexões.
  Widget get _recuoDaMarca =>
      SizedBox(width: TamanhosAcesso.marcarRotaCliente.largura);

  /// Uma conexão: a caixa que a habilita, o nome dela, o endereço (e a porta) e a situação.
  /// No WTS, a conta do Windows fica embaixo, nas mesmas colunas do nome e do servidor.
  Widget _campoRota(_Rota rota) {
    final nome = _nome(rota);
    final wts = rota == _Rota.wts;
    final habilitada = _habilitadas.contains(rota);
    final bloqueado = _ocupado || !_editando;
    final resultado = _resultados[rota];
    final estado = habilitada
        ? resultado?.$2 ?? 'Conexão ainda não verificada'
        : 'Rota desativada';
    final id = rota.name;
    return col(
      [
        lin(
          [
            SizedBox(
              width: TamanhosAcesso.marcarRotaCliente.largura,
              child: Marcar(
                valor: habilitada,
                compacto: true,
                dica: habilitada ? 'Desabilitar $nome' : 'Habilitar $nome',
                idLayout: 'Marcar.acesso_servidor.rota.$id',
                desabilitado: bloqueado,
                aoMudar: (valor) => setState(() {
                  _cancelarTeste();
                  if (valor == true) {
                    _habilitadas.add(rota);
                  } else {
                    _habilitadas.remove(rota);
                    _resultados.remove(rota);
                  }
                  _sincronizarTipos();
                }),
              ),
            ),
            _campo(
              'nome.$id',
              rota.rotuloDoNome,
              _nomesRota[rota]!,
              largura: TamanhosAcesso.nomeRotaCliente.largura,
              maximo: _nomeConexaoMax,
              inativo: !habilitada,
            ),
            if (wts) ...[
              _campoWts(habilitada),
              // Sem porta: a situação fica na mesma coluna das conexões remotas.
              SizedBox(width: TamanhosAcesso.portaCliente.largura),
            ] else ...[
              _campo(
                id,
                'Endereço remoto (HTTPS)',
                _destino(rota),
                largura: TamanhosAcesso.enderecoRemotoCliente.largura,
                inativo: !habilitada,
                limparResultados: [rota],
              ),
              _campo(
                '${id}Porta',
                'Porta',
                _campoPorta(rota),
                largura: TamanhosAcesso.portaCliente.largura,
                inativo: !habilitada,
                limparResultados: [rota],
              ),
            ],
            _indicadorRota(
              id,
              rota,
              '$nome · $estado',
              resultado,
              desabilitado: !habilitada,
            ),
          ],
          idLayout: 'Grupo.acesso_servidor.lin.$id',
          quebra: true,
        ),
        // Recolhida, a conta do WTS continua ocupando o lugar: o cartão já nasce na altura
        // da linha aberta e não muda de tamanho ao expandir.
        if (wts)
          Visibility(
            visible: _wtsExpandido,
            maintainSize: true,
            maintainAnimation: true,
            maintainState: true,
            child: lin(
              [
                _recuoDaMarca,
                _campo(
                  'usuarioWts',
                  'Usuário do Windows',
                  _usuarioWts,
                  largura: TamanhosAcesso.usuarioWtsCliente.largura,
                  inativo: !habilitada,
                ),
                _campo(
                  'senhaWts',
                  'Senha do Windows',
                  _senhaWts,
                  largura: TamanhosAcesso.senhaWtsCliente.largura,
                  inativo: !habilitada,
                  segredo: true,
                ),
              ],
              idLayout: 'Grupo.acesso_servidor.lin.contaWts',
              quebra: true,
            ),
          ),
      ],
      idLayout: 'Grupo.acesso_servidor.col.$id',
      justa: true,
    );
  }

  Widget _campoWts(bool habilitada) => Stack(
    key: const ValueKey('Campo.acesso_servidor.wts'),
    alignment: Alignment.centerRight,
    children: [
      _campo(
        'wts',
        'Servidor WTS',
        _wts,
        largura: TamanhosAcesso.servidorWtsCliente.largura,
        inativo: !habilitada,
        sufixo: SizedBox(
          width:
              ajusteLayout(
                context,
                'Botao.acesso_servidor.expandirWts',
              ).largura ??
              TamanhosAcesso.acaoRotaCliente.largura,
        ),
        limparResultados: const [_Rota.wts],
      ),
      // A seta continua disponível quando o endereço está desabilitado.
      Positioned(
        right: 4,
        child: _iconeRota(
          _wtsExpandido ? Icons.expand_less : Icons.expand_more,
          'expandirWts',
          _wtsExpandido ? 'Recolher WTS' : 'Expandir WTS',
          () => setState(() => _wtsExpandido = !_wtsExpandido),
          desabilitado: _ocupado,
        ),
      ),
    ],
  );

  @override
  Widget build(BuildContext context) {
    return Stack(
      children: [
        if (_pedindoConta)
          Positioned.fill(
            bottom: 32,
            child: LoginBaiacu(
              entrarNoServidor: _autenticar,
              ocupado: _ocupado,
              mensagem: _mensagem,
              cliente: true,
            ),
          )
        else
          Positioned.fill(
            top: 54,
            bottom: 32,
            // Com as configurações abertas por cima, o cartão de acesso fica só de fundo.
            child: ExcludeFocus(
              excluding: _configuracoes,
              child: IgnorePointer(
                ignoring: _configuracoes,
                child: _painelAcesso(),
              ),
            ),
          ),
        if (_pedindoConta)
          Positioned(
            left: 16,
            bottom: 12,
            child: Botao(
              'Voltar',
              idLayout: 'Botao.acesso_servidor.voltarDoLogin',
              largura: TamanhosAcesso.voltarConfiguracaoCliente.largura,
              altura: TamanhosAcesso.voltarConfiguracaoCliente.altura,
              icone: Icons.arrow_back,
              fundo: corBotaoModoAcesso,
              cor: Colors.white,
              desabilitado: _ocupado,
              aoClicar: () {
                setState(() {
                  _limparSessao();
                  _mensagem = '';
                });
                _acompanharStatus();
              },
            ),
          ),
        if (!_configuracoes && !_pedindoConta)
          BotaoModoAcesso(
            modoCliente: false,
            aoAlternar: _voltar,
            desabilitado: _saindo || _ocupado,
          ),
        if (widget.versao != null)
          Positioned(
            right: 16,
            bottom: 12,
            child: Tx(
              'Versão ${widget.versao}',
              tam: Letra.apoio,
              cor: Theme.of(context).colorScheme.onSurfaceVariant,
              idLayout: 'Texto.acesso_servidor.versao',
            ),
          ),
        // Configurações do cliente: janela por cima do acesso, como as outras do programa.
        if (_configuracoes && !_pedindoConta) ...[
          const Positioned.fill(
            child: ModalBarrier(dismissible: false, color: Colors.black54),
          ),
          Positioned.fill(child: _painelConfiguracoes()),
        ],
      ],
    );
  }

  Widget _seletor({bool configuracao = false}) => ListaSuspensa(
    estado: !configuracao && _configuracoes
        ? (_seletorPerfilFundo
            ..opcoes = _seletorPerfil.opcoes
            ..por(_seletorPerfil.valor))
        : _seletorPerfil,
    rotulo: 'Perfil de conexão',
    largura: configuracao
        ? TamanhosAcesso.seletorPerfilConfiguracao.largura!
        : TamanhosAcesso.seletorCliente.largura!,
    desabilitado: _ocupado || _editando || _perfis.isEmpty,
    idLayout: configuracao
        ? 'Campo.acesso_servidor.seletorPerfilConfig'
        : 'Campo.acesso_servidor.seletorPerfil',
    aoSelecionar: (id) {
      if (id != null && _perfis.containsKey(id)) _selecionarPerfil(id);
    },
  );

  Widget _editarPerfil() {
    // Sem perfil, os campos somem mas guardam o lugar: o cartão mantém a mesma altura.
    final temPerfil = _perfilId.isNotEmpty;
    Widget doPerfil(Widget filho) => Visibility(
      visible: temPerfil,
      maintainSize: true,
      maintainAnimation: true,
      maintainState: true,
      child: filho,
    );
    return col(
      [
        lin(
          [
            _recuoDaMarca,
            _seletor(configuracao: true),
            doPerfil(
              _campo(
                'nomePerfil',
                'Nome do perfil',
                _nomePerfil,
                largura: TamanhosAcesso.nomePerfilConfiguracao.largura,
              ),
            ),
          ],
          idLayout: 'Grupo.acesso_servidor.lin.perfil',
          quebra: true,
        ),
        // Respiro entre o perfil e as conexões dele.
        const SizedBox(height: TamanhosAcesso.respiroConfiguracaoCliente),
        doPerfil(_campoRota(_Rota.remota1)),
        doPerfil(_campoRota(_Rota.remota2)),
        doPerfil(
          lin(
            [
              _recuoDaMarca,
              _campo(
                'codigo',
                'Código de acesso',
                _codigo,
                segredo: true,
                largura: TamanhosAcesso.codigoCliente.largura,
                dica:
                    'O código vale para ${_nome(_Rota.remota1)} e ${_nome(_Rota.remota2)}. Copie-o no painel do servidor, em Configurações do servidor › Servidor.',
                limparResultados: const [_Rota.remota1, _Rota.remota2],
              ),
            ],
            idLayout: 'Grupo.acesso_servidor.lin.codigo',
            quebra: true,
          ),
        ),
        doPerfil(_campoRota(_Rota.wts)),
        // Respiro entre o WTS e os botões do rodapé.
        const SizedBox(height: TamanhosAcesso.respiroConfiguracaoCliente),
      ],
      idLayout: 'Grupo.acesso_servidor.col.configuracoes',
      justa: true,
      rolar:
          ajusteLayout(
            context,
            'Grupo.acesso_servidor.col.configuracoes',
          ).altura !=
          null,
    );
  }

  /// Rodapé: à esquerda, Novo perfil (ou Excluir perfil durante a edição); à direita,
  /// Editar (ou Salvar). O aviso fica no meio, sem mudar a altura do cartão.
  Widget _rodapeConfiguracoes() => LayoutBuilder(
    builder: (context, limites) {
      final esquerda = _editando
          ? Botao.contorno(
              'Excluir perfil',
              icone: Icones.excluir,
              idLayout: 'Botao.acesso_servidor.excluirPerfil',
              largura: TamanhosAcesso.excluirPerfilCliente.largura,
              altura: TamanhosAcesso.excluirPerfilCliente.altura,
              cor: Theme.of(context).colorScheme.error,
              desabilitado: _ocupado || _falhaNosPerfis,
              aoClicar: _excluirPerfil,
            )
          : Botao.contorno(
              'Novo perfil',
              icone: Icones.incluir,
              idLayout: 'Botao.acesso_servidor.novoPerfil',
              largura: TamanhosAcesso.novoPerfilCliente.largura,
              altura: TamanhosAcesso.novoPerfilCliente.altura,
              desabilitado: _ocupado || _falhaNosPerfis,
              aoClicar: _novoPerfil,
            );
      final direita = _editando
          ? Botao(
              'Salvar',
              icone: Icons.save,
              idLayout: 'Botao.acesso_servidor.salvarPerfil',
              largura: TamanhosAcesso.salvarPerfilCliente.largura,
              altura: TamanhosAcesso.salvarPerfilCliente.altura,
              desabilitado: _ocupado || _falhaNosPerfis,
              aoClicar: _salvarConfiguracoes,
            )
          : Botao.contorno(
              'Editar',
              icone: Icones.editar,
              idLayout: 'Botao.acesso_servidor.editarPerfil',
              largura: TamanhosAcesso.editarPerfilCliente.largura,
              altura: TamanhosAcesso.editarPerfilCliente.altura,
              desabilitado: _ocupado || _falhaNosPerfis || _perfilId.isEmpty,
              aoClicar: () => setState(() => _editando = true),
            );
      final aviso = _mensagem.isEmpty
          ? null
          : Tx(
              _mensagem,
              tam: Letra.apoio,
              alinhar: TextAlign.center,
              linhas: 2,
              corte: TextOverflow.ellipsis,
              dica: _mensagem,
              idLayout: 'Texto.acesso_servidor.mensagemConfig',
            );
      // Sem lugar para os dois botões e o aviso numa linha (cartão estreito ou letras
      // ampliadas no Windows), os itens quebram em vez de passar da borda.
      if (limites.maxWidth < TamanhosAcesso.rodapeConfiguracaoEmLinha) {
        return lin(
          [esquerda, direita, if (aviso != null) aviso],
          idLayout: 'Grupo.acesso_servidor.lin.rodape',
          principal: MainAxisAlignment.spaceBetween,
          largura: double.infinity,
          quebra: true,
        );
      }
      return lin([
        esquerda,
        Expanded(child: aviso ?? const SizedBox.shrink()),
        direita,
      ], idLayout: 'Grupo.acesso_servidor.lin.rodape');
    },
  );

  List<Widget> _acessoPerfil() {
    final rota = _rotaSelecionada;
    return [
      // Um pouco mais de folga entre as duas listas e o botão do que no resto do cartão.
      col(
        [
          _seletor(),
          _tipoComStatus(rota),
          Botao(
            'Conectar',
            idLayout: 'Botao.acesso_servidor.conectar',
            aoClicar: _conectar,
            desabilitado: _ocupado || rota == null,
            largura: TamanhosAcesso.conectarCliente.largura,
            altura: TamanhosAcesso.conectarCliente.altura,
          ),
        ],
        idLayout: 'Grupo.acesso_servidor.col.acesso',
        espaco: 22,
        cruzado: CrossAxisAlignment.center,
        justa: true,
      ),
      if (_perfis.isEmpty)
        const Tx(
          'Crie um perfil em Configurações.',
          idLayout: 'Texto.acesso_servidor.semPerfil',
        )
      else if (rota == null)
        const Tx(
          'Habilite um método de conexão nas Configurações.',
          idLayout: 'Texto.acesso_servidor.semMetodo',
        ),
    ];
  }

  Widget _tipoComStatus(_Rota? rota) => LayoutBuilder(
    key: const ValueKey('tipoComStatus'),
    builder: (context, limites) {
      const espaco = 2.0;
      final larguraIndicador =
          ajusteLayout(
            context,
            'Indicador.acesso_servidor.rota.selecionada',
          ).largura ??
          TamanhosAcesso.acaoRotaCliente.largura!;
      final larguraTipo =
          ajusteLayout(context, 'Campo.acesso_servidor.seletorTipo').largura ??
          TamanhosAcesso.seletorCliente.largura!;
      final resultado = _resultados[rota];
      final estado = resultado?.$2 ?? 'Conexão ainda não verificada';
      final centralizar =
          rota != null &&
          limites.maxWidth >= larguraTipo + (larguraIndicador + espaco) * 2;
      return lin(
        [
          if (centralizar) SizedBox(width: larguraIndicador),
          ListaSuspensa(
            estado: _seletorTipo,
            rotulo: 'Tipo de conexão',
            largura: TamanhosAcesso.seletorCliente.largura!,
            buscar: false,
            desabilitado: _ocupado || rota == null,
            idLayout: 'Campo.acesso_servidor.seletorTipo',
            aoSelecionar: _selecionarTipo,
          ),
          if (rota != null)
            _indicadorRota(
              'selecionada',
              rota,
              '${_nome(rota)} · $estado',
              resultado,
            ),
        ],
        principal: MainAxisAlignment.center,
        espaco: espaco,
        quebra: true,
        idLayout: 'Grupo.acesso_servidor.lin.tipo',
      );
    },
  );

  /// Fecha as configurações (o X e o Esc). Durante a edição, descarta o que não foi salvo,
  /// como as outras janelas do programa.
  void _fecharConfiguracoes() {
    if (_ocupado) return;
    _trocarPagina(false);
  }

  /// Esc fecha as configurações com o foco em qualquer lugar (num campo, num botão ou em
  /// nenhum), como nas outras janelas do programa. Com a confirmação de exclusão aberta, a
  /// tela está ocupada e o Esc fecha só a confirmação.
  bool _tecla(KeyEvent e) {
    if (editorLayoutAtivo || !mounted) return false;
    if (e is KeyDownEvent &&
        e.logicalKey == LogicalKeyboardKey.escape &&
        _configuracoes &&
        !_pedindoConta) {
      _fecharConfiguracoes();
    }
    return false;
  }

  Widget _painelConfiguracoes() => FocusScope(
    autofocus: true,
    child: Center(
      // Altura limitada pela janela: se o conteúdo não couber, ele rola dentro do cartão e o
      // rodapé (Salvar, Excluir perfil) continua à vista e clicável.
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 12),
        // Altura do conteúdo (com o WTS aberto); o editor de layout pode fixar outra.
        child: cartaoAcesso(
          idLayout: 'Cartao.acesso_servidor.configuracoes',
          largura: TamanhosAcesso.configuracaoCliente.largura!,
          altura: TamanhosAcesso.configuracaoCliente.altura,
          ajustarAltura: true,
          espaco: 16,
          marca: false,
          rodape: _rodapeConfiguracoes(),
          itens: [
            // Título no meio e o X no canto, como nas janelas do programa.
            lin([
              SizedBox(width: TamanhosDialogos.botaoFecharEsc.largura),
              const Expanded(
                child: Tx(
                  'Configurações do cliente',
                  tam: Letra.titulo,
                  peso: FontWeight.bold,
                  alinhar: TextAlign.center,
                  idLayout: 'Texto.acesso_servidor.tituloConfig',
                ),
              ),
              BotaoIcone(
                Icons.close,
                dica: 'Fechar (Esc)',
                desabilitado: _ocupado,
                largura: TamanhosDialogos.botaoFecharEsc.largura,
                altura: TamanhosDialogos.botaoFecharEsc.altura,
                idLayout: 'Botao.acesso_servidor.fecharConfiguracoes',
                aoClicar: _fecharConfiguracoes,
              ),
            ], idLayout: 'Grupo.acesso_servidor.lin.tituloConfig'),
            Tx(
              PerfilServidor.portatil
                  ? 'Na versão portátil, os perfis de conexão ficam na pasta do Baiacu e vão junto com ela: quem tiver a pasta tem acesso a eles.'
                  : 'Os perfis de conexão ficam protegidos na sua conta do Windows: os outros usuários deste computador não os veem nem usam.',
              tam: Letra.apoio,
              cor: Theme.of(context).colorScheme.onSurfaceVariant,
              idLayout: 'Texto.acesso_servidor.protecaoPerfis',
            ),
            _editarPerfil(),
          ],
        ),
      ),
    ),
  );

  /// Largura da ilustração dos computadores ligados ao servidor (a dos campos).
  static const _larguraMarca = 290.0;

  /// Espaço entre a ilustração e o perfil de conexão (além do espaço normal entre os itens).
  static const _respiroMarca = 10.0;

  /// Espaço entre o título (e a engrenagem) e a ilustração.
  static const _respiroTitulo = 14.0;

  Widget _painelAcesso() {
    final cartao = cartaoAcesso(
      idLayout: 'Cartao.acesso_servidor.acesso',
      largura: TamanhosAcesso.cartaoCliente.largura!,
      ajustarAltura: true,
      espaco: 16,
      marca: false,
      itens: [
        const Tx(
          'Acesso ao servidor',
          tam: Letra.titulo,
          peso: FontWeight.bold,
          idLayout: 'Texto.acesso_servidor.titulo',
        ),
        // Os computadores ligados ao baiacu de coroa do servidor (linhas tracejadas andando).
        // Com um respiro embaixo, antes do perfil de conexão.
        ElementoLayoutGenerico(
          idLayout: 'Grupo.acesso_servidor.marca',
          width: _larguraMarca,
          height:
              _larguraMarca * MarcaClienteServidor.proporcao +
              _respiroMarca +
              _respiroTitulo,
          textoOriginal: 'Computadores ligados ao servidor',
          child: const Padding(
            padding: EdgeInsets.only(
              top: _respiroTitulo,
              bottom: _respiroMarca,
            ),
            child: MarcaClienteServidor(),
          ),
        ),
        ..._acessoPerfil(),
        // A mensagem só ocupa espaço quando existe: sem ela, o cartão termina no Conectar.
        if (_mensagem.isNotEmpty)
          ElementoLayoutGenerico(
            idLayout: 'Grupo.acesso_servidor.avisoAcesso',
            width: double.infinity,
            height: TamanhosAcesso.mensagemCliente.altura,
            child: SingleChildScrollView(
              child: Tx(
                _mensagem,
                alinhar: TextAlign.center,
                idLayout: 'Texto.acesso_servidor.mensagem',
              ),
            ),
          ),
      ],
    );
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 12),
        child: Stack(
          children: [
            cartao,
            Positioned(
              right: 20,
              top: 20,
              child: BotaoIcone(
                Icons.settings_outlined,
                dica: 'Configurações',
                idLayout: 'Botao.acesso_servidor.configuracoes',
                desabilitado: _ocupado,
                aoClicar: () => _trocarPagina(true),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
