/// Baiacu NFS-e pelo navegador (B3, Etapa 1): a página vem do Baiacu NFS-e Server, o login é só
/// usuário e senha, e depois abre o mesmo programa do Modo Cliente, falando com esse servidor
/// pela ponte dele (`ws` relativo ao `<base href>`).
///
/// Compilar: `flutter build web --wasm --target lib/flutter/main_web_cliente.dart`.
library;

import 'dart:async';
import 'dart:js_interop';
import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart' show rootBundle;
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:web/web.dart' as web;

import 'acesso/acesso.dart' show FundoAcesso, LoginBaiacu, Usuario;
import 'acesso/nucleo_servidor.dart';
import 'app/app.dart';
import 'app/casca.dart';
import 'editor_layout.dart';
import 'escala.dart';
import 'nucleo_wasm.dart';
import 'servidor/vigia_desenho_web.dart';
import 'tema.dart';
import 'trilha.dart';

Future<void> main() async {
  LigacaoComEscala.iniciar();
  // O núcleo do navegador (WebAssembly) carrega junto com o leiaute da tela.
  final (layout, _) = await (
    rootBundle.loadString('configs/layout_visual.json'),
    NucleoWasm.carregar(),
  ).wait;
  Nucleo.modoCliente = true;
  // A trilha da tela vai ao log do servidor; antes do login, as linhas esperam na fila.
  Trilha.instalar(
    (linhas) => Nucleo.chamar<Object?>('registro.registrar', {
      'nome': 'tela',
      'linhas': linhas,
    }),
  );
  Trilha.computador = 'navegador';
  runApp(BaiacuWeb(layout: layout));
  // Se o navegador parar de desenhar a tela (perdeu o WebGL), a página recarrega sozinha.
  VigiaDoDesenho.iniciar();
}

class BaiacuWeb extends StatefulWidget {
  const BaiacuWeb({super.key, required this.layout});

  /// `configs/layout_visual.json` (o mesmo do programa).
  final String layout;

  @override
  State<BaiacuWeb> createState() => _BaiacuWebState();
}

class _BaiacuWebState extends State<BaiacuWeb> {
  App? _app;

  /// Identifica esta aba para o servidor durante a sessão (o computador é o cookie da ponte).
  final _identificador = List.generate(
    16,
    (_) => Random.secure().nextInt(256).toRadixString(16).padLeft(2, '0'),
  ).join();
  NucleoServidor? _canal;
  bool _ocupado = false;
  String _mensagem = '';

  Future<void> _autenticar(
    String login,
    String senha,
    Future<void> Function(Usuario) comemorar,
  ) async {
    if (_ocupado) return;
    setState(() {
      _ocupado = true;
      _mensagem = '';
    });
    NucleoServidor? canal;
    var autenticado = false;
    var aberto = false;
    try {
      canal = await NucleoServidor.conectar('', '', _identificador);
      final identidade = await canal.chamar<Map<String, dynamic>>('identidade');
      if (identidade['protocolo'] != 1 || identidade['aplicativo'] != true) {
        throw ErroNucleo(
          'ServidorIncompativel',
          'Este servidor não oferece o Baiacu pelo navegador. Atualize o Baiacu NFS-e Server.',
        );
      }
      final acesso = await canal.chamar<Map<String, dynamic>>('entrar', {
        'login': login.trim(),
        'senha': senha,
      });
      autenticado = true;
      final usuario = Usuario.deJson(acesso['usuario'] as Map<String, dynamic>);
      Nucleo.baseServidor = identidade['base'] as String?;
      Nucleo.recursosServidor = {...?(identidade['recursos'] as List?)?.cast<String>()};
      await comemorar(usuario);
      Nucleo.servidor = canal;
      _canal = canal;
      // O que o núcleo do Windows responde na hora e o do navegador não tem (valores fixos),
      // junto com a abertura do programa.
      Nucleo.esquecerFixos();
      await Nucleo.lerFixos();
      final app = await App.conectar(
        usuario,
        aoSair: _saiu,
        aoMudarAparencia: () {
          if (mounted) setState(() {});
        },
        sairDoServidor: _desconectar,
      );
      aberto = true;
      if (!mounted) {
        app.encerrar();
        return;
      }
      setState(() => _app = app);
      final atual = canal;
      unawaited(atual.fim.then((_) => _aoCair(atual)));
    } on ErroNucleo catch (erro, pilha) {
      web.console.warn('Baiacu: falha ao entrar: ${erro.tipo}\n$pilha'.toJS);
      _avisar(erro.msg);
    } catch (erro, pilha) {
      web.console.error('Baiacu: falha ao entrar: $erro\n$pilha'.toJS);
      _avisar('Não foi possível entrar. Confira a conexão com o servidor e tente de novo.');
    } finally {
      if (!aberto) {
        if (identical(Nucleo.servidor, canal)) Nucleo.servidor = null;
        if (identical(_canal, canal)) _canal = null;
        if (canal != null) {
          // Login aceito mas o programa não abriu: a sessão sai já no servidor (sem esperar a
          // tolerância de queda), como no Modo Cliente do Windows.
          if (autenticado) {
            try {
              await canal.chamar<Object?>('sair').timeout(const Duration(seconds: 2));
            } catch (_) {
              // A conexão é encerrada mesmo se o servidor já não responder.
            }
          }
          canal.fechar();
        }
      }
      if (mounted) setState(() => _ocupado = false);
    }
  }

  void _avisar(String mensagem) {
    if (mounted) setState(() => _mensagem = mensagem);
  }

  Future<void> _desconectar() async {
    final canal = _canal;
    _canal = null;
    Nucleo.servidor = null;
    Nucleo.baseServidor = null;
    if (canal == null) return;
    try {
      await canal.chamar<Object?>('sair').timeout(const Duration(seconds: 2));
    } catch (_) {
      // A conexão é encerrada mesmo se o servidor já não responder.
    } finally {
      canal.fechar();
    }
  }

  /// A conexão terminou sozinha (tempo de reconexão esgotado, sessão encerrada no servidor).
  void _aoCair(NucleoServidor canal) {
    if (!mounted || !identical(_canal, canal)) return;
    final motivo = canal.mensagemDoFim;
    _canal = null;
    Nucleo.servidor = null;
    Nucleo.baseServidor = null;
    _app?.encerrar();
    _saiu();
    _avisar(
      motivo.isNotEmpty
          ? motivo
          : 'Servidor desconectado. Entre novamente para continuar.',
    );
  }

  void _saiu() {
    Trilha.tela = 'Acesso';
    // A tela de acesso usa sempre as cores padrão.
    aparenciaAtual = Aparencia.padrao;
    if (mounted) setState(() => _app = null);
  }

  @override
  Widget build(BuildContext context) {
    final app = _app;
    final cores = app == null ? Aparencia.padrao : aparenciaAtual;
    return MaterialApp(
      title: 'Baiacu NFS-e',
      debugShowCheckedModeBanner: false,
      theme: temaApp(
        cores: cores,
        plataforma: TargetPlatform.windows,
        fonte: 'Selawik',
      ),
      themeMode: ThemeMode.light,
      locale: const Locale('pt', 'BR'),
      supportedLocales: const [Locale('pt', 'BR'), Locale('en', 'US')],
      localizationsDelegates: const [
        GlobalMaterialLocalizations.delegate,
        GlobalWidgetsLocalizations.delegate,
        GlobalCupertinoLocalizations.delegate,
      ],
      builder: (context, child) => EditorLayout(
        raiz: '',
        conteudo: widget.layout,
        child: NaEscala(child: child!),
      ),
      home: Scaffold(
        backgroundColor: corHex(cores.fundo),
        body: app != null
            ? Casca(key: ObjectKey(app), app: app)
            : Stack(
                fit: StackFit.expand,
                children: [
                  const Positioned.fill(child: FundoAcesso()),
                  Positioned.fill(
                    bottom: 32,
                    child: LoginBaiacu(
                      entrarNoServidor: _autenticar,
                      ocupado: _ocupado,
                      mensagem: _mensagem,
                      cliente: true,
                    ),
                  ),
                ],
              ),
      ),
    );
  }
}
