/// Telas de ACESSO: login, primeiro acesso (cria o master e mostra a senha mestra), recriação
/// do arquivo de chaves e redefinição do master pela senha mestra.
///
/// Antes de alguém se autenticar o banco cifrado não revela nada — nem se há usuários. O que
/// decide a tela é o ARQUIVO: ainda não existe (primeiro acesso) ou existe.
library;

import 'dart:async';
import 'dart:convert' show utf8;
import 'dart:io' show Platform;
import 'dart:math' as math;

import 'package:crypto/crypto.dart' show sha256;
import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/material.dart';

import '../editor_layout.dart';

import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/services.dart';
import 'package:flutter_svg/flutter_svg.dart';

import '../estilo.dart';
import '../icones.dart';
import '../kit/basico.dart';
import '../kit/campo.dart';
import '../kit/svg_suave.dart';
import '../kit/flet.dart' show col, Rolagem, tempoCopiado;
import '../nucleo.dart';
import '../tema.dart';
import '../trilha.dart' show ForaDaTrilha, SecaoNaTrilha;
import 'acesso_servidor.dart'
    if (dart.library.js_interop) 'acesso_servidor_web.dart';
import 'botao_modo.dart';

/// Usuário autenticado (o que o núcleo devolve no login).
class Usuario {
  const Usuario({
    required this.id,
    required this.login,
    required this.nome,
    required this.nivel,
    required this.ativo,
  });

  factory Usuario.deJson(Map<String, dynamic> j) => Usuario(
    id: j['id'] as int,
    login: j['login'] as String,
    nome: j['nome'] as String,
    nivel: j['nivel'] as int,
    ativo: j['ativo'] as bool,
  );

  final int id;
  final String login;
  final String nome;
  final int nivel;
  final bool ativo;

  static const nivelMaster = 4;
  bool get master => nivel >= nivelMaster;
  String get nivelNome => 'Nível $nivel';

  Map<String, Object?> paraJson() => {
    'id': id,
    'login': login,
    'nome': nome,
    'nivel': nivel,
    'ativo': ativo,
  };
}

const loginMax = 20; // comprimento máximo do login
const nomeMax = 20; // comprimento máximo do nome
const politicaSenha =
    'A senha deve ter no mínimo 8 caracteres, com letra maiúscula, letra minúscula, '
    'número e caractere especial.';

/// O que a senha mestra abre (o mesmo texto no Baiacu e no painel do servidor).
const textoSenhaMestra =
    'Com ela e o arquivo dados.db abre-se o banco inteiro em qualquer '
    'computador e redefine-se o usuário master. Sem ela, se as senhas dos '
    'usuários forem esquecidas, os dados do banco não podem ser recuperados.';

// Cores da marca nas telas de acesso (as mesmas da capa do manual e da página do projeto).
const _corLaranja = Color(0xFFF97316);

void _registrar(String nivel, String msg) {
  Nucleo.chamar<Object?>('registro.registrar', {
    'nome': 'gui',
    'nivel': nivel,
    'msg': msg,
  });
}

/// Só letras ASCII, em maiúsculas, até [loginMax] (o campo de login enquanto se digita).
String mascaraLogin(String t) {
  final b = StringBuffer();
  for (final c in t.runes) {
    final letra = (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A);
    if (letra) b.writeCharCode(c);
  }
  final s = b.toString().toUpperCase();
  return s.length > loginMax ? s.substring(0, loginMax) : s;
}

enum _Tela {
  carregando,
  erroDePartida,
  primeiroAcesso,
  recuperarChaves,
  login,
  redefinirMaster,
  senhaMestra,
  servidor,
}

/// Decide e mostra a tela de acesso; chama [aoEntrar] com o usuário autenticado.
class TelaAcesso extends StatefulWidget {
  const TelaAcesso({
    super.key,
    required this.aoEntrar,
    this.aoPreparar,
    this.aoEntrarCliente,
    this.aoPerderSessaoCliente,
    this.modoClienteInicial = false,
    this.alternarModo,
    this.versao,
  });

  final ValueChanged<Usuario> aoEntrar;
  final VoidCallback? aoPreparar;
  final Future<void> Function(Usuario, Future<void> Function())?
  aoEntrarCliente;
  final VoidCallback? aoPerderSessaoCliente;
  final bool modoClienteInicial;
  final Future<bool> Function(bool cliente)? alternarModo;
  final String? versao;

  @override
  State<TelaAcesso> createState() => _TelaAcessoState();
}

class _TelaAcessoState extends State<TelaAcesso> {
  _Tela _tela = _Tela.carregando;
  // Primeiro acesso concluído: a senha mestra recém-gerada e o master criado.
  String _erroDePartida = '';
  String _senhaMestra = '';
  Usuario? _novoMaster;
  Widget? _cartaoDeTras;
  bool _alternandoModo = false;

  @override
  void initState() {
    super.initState();
    if (widget.modoClienteInicial) {
      _tela = _Tela.servidor;
    } else {
      _decidir();
    }
  }

  Future<void> _decidir() async {
    try {
      final estado = await Nucleo.chamar<String>('banco.estado');
      _Tela tela;
      if (estado == 'novo') {
        tela = _Tela.primeiroAcesso;
      } else if (!await Nucleo.chamar<bool>('banco.destrancado') &&
          !await Nucleo.chamar<bool>('chaves.arquivo_integro')) {
        tela = _Tela.recuperarChaves;
      } else {
        tela = _Tela.login;
      }
      if (!mounted) return;
      setState(() => _tela = tela);
    } on ErroNucleo catch (erro) {
      if (widget.aoPreparar != null) rethrow;
      if (!mounted) return;
      setState(() {
        _erroDePartida = erro.msg;
        _tela = _Tela.erroDePartida;
      });
      return;
    }
    final confirmar = widget.aoPreparar;
    if (confirmar != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) confirmar();
      });
    }
  }

  void _ir(_Tela tela) => setState(() => _tela = tela);

  Future<bool> _alternar(bool cliente) async {
    if (_alternandoModo) return false;
    _alternandoModo = true;
    try {
      return await widget.alternarModo?.call(cliente) ?? true;
    } finally {
      _alternandoModo = false;
    }
  }

  Future<void> _abrirCliente() async {
    if (await _alternar(true) && mounted) _ir(_Tela.servidor);
  }

  @override
  Widget build(BuildContext context) {
    final Widget conteudo = switch (_tela) {
      _Tela.carregando => const SizedBox.shrink(),
      _Tela.erroDePartida => _centro(
        cartaoAcesso(
          largura: 500,
          espaco: 16,
          itens: [
            texto(
              'Não foi possível iniciar o Baiacu',
              tamanho: Letra.titulo,
              idLayout: 'Acesso.erroDePartida.titulo',
            ),
            texto(_erroDePartida, idLayout: 'Acesso.erroDePartida.mensagem'),
            ElementoLayoutGenerico(
              width: TamanhosAcesso.botaoAcao.largura,
              height: TamanhosAcesso.botaoAcao.altura,
              idLayout: 'TamanhosAcesso.botaoTentarNovamente',
              textoOriginal: 'Tentar novamente',
              child: FilledButton(
                onPressed: () {
                  _ir(_Tela.carregando);
                  _decidir();
                },
                child: Text(
                  ajusteLayout(
                    context,
                    'TamanhosAcesso.botaoTentarNovamente',
                  ).exibir('Tentar novamente'),
                ),
              ),
            ),
          ],
        ),
      ),
      _Tela.login => LoginBaiacu(
        aoEntrar: widget.aoEntrar,
        aoRedefinir: () => _ir(_Tela.redefinirMaster),
      ),
      _Tela.primeiroAcesso => _PrimeiroAcesso(
        aoCriar: (usuario, senhaMestra, cartao) {
          setState(() {
            _novoMaster = usuario;
            _senhaMestra = senhaMestra;
            _cartaoDeTras = cartao;
            _tela = _Tela.senhaMestra;
          });
        },
      ),
      _Tela.recuperarChaves => _RecuperarChaves(
        aoContinuar: () => _ir(_Tela.login),
      ),
      _Tela.redefinirMaster => RedefinirMaster(
        aoVoltar: () => _ir(_Tela.login),
      ),
      _Tela.senhaMestra => _PopupSenhaMestra(
        senha: _senhaMestra,
        fundo: _cartaoDeTras!,
        aoConcluir: () => widget.aoEntrar(_novoMaster!),
      ),
      _Tela.servidor => AcessoServidor(
        salvarPerfil: true,
        aoEntrar: widget.aoEntrarCliente,
        aoPerderSessao: widget.aoPerderSessaoCliente,
        versao: widget.versao,
        podeVoltar: () => _alternar(false),
        aoVoltar: () {
          _ir(_Tela.carregando);
          _decidir();
        },
      ),
    };
    return Stack(
      clipBehavior: Clip.hardEdge,
      children: [
        const Positioned.fill(child: FundoAcesso()),
        KeyedSubtree(key: ValueKey(_tela), child: conteudo),
        // Também no primeiro acesso: um computador que só vai usar o servidor não precisa
        // criar um banco local.
        if (_tela == _Tela.login || _tela == _Tela.primeiroAcesso)
          BotaoModoAcesso(modoCliente: true, aoAlternar: _abrirCliente),
        if (_tela != _Tela.servidor && widget.versao != null)
          Positioned(
            right: 16,
            bottom: 12,
            child: texto(
              'Versão ${widget.versao}',
              tamanho: Letra.apoio,
              cor: Theme.of(context).colorScheme.onSurfaceVariant,
              idLayout: 'Texto.acesso.versao',
            ),
          ),
      ],
    );
  }
}

/// Ocupa a página inteira e centraliza o cartão nos dois eixos.
Widget _centro(Widget cartao) =>
    Container(alignment: Alignment.center, child: cartao);

/// Fundo limpo das telas de acesso: degradê suave na cor do tema e dois círculos bem claros
/// nos cantos, sem textura.
class FundoAcesso extends StatelessWidget {
  const FundoAcesso({super.key});

  @override
  Widget build(BuildContext context) {
    final cor = Theme.of(context).colorScheme.primary;
    Widget bola(double tamanho, double opacidade) => Container(
      width: tamanho,
      height: tamanho,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: comOpacidade(cor, opacidade),
      ),
    );
    return DecoratedBox(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [
            const Color(0xFFFBFBFE),
            Color.lerp(Colors.white, cor, 0.07)!,
          ],
        ),
      ),
      child: Stack(
        clipBehavior: Clip.hardEdge,
        children: [
          Positioned(right: -160, top: -160, child: bola(460, 0.06)),
          Positioned(left: -120, bottom: -140, child: bola(340, 0.05)),
        ],
      ),
    );
  }
}

/// Preferência da animação do baiacu no login ("0" = desligada; padrão: ligada). Cada usuário
/// escolhe a sua em Configurações › Personalização ([chaveAnimacaoLogin]), guardada neste
/// computador. Sem a escolha do usuário, vale esta, do computador (a das versões anteriores).
const metaAnimacaoLogin = 'ui.animacao_login';

/// Chave da animação do login do usuário [usuarioId]. No modo cliente, leva um resumo da base
/// do servidor ([base] ou a do servidor conectado): o mesmo número de usuário em outro servidor
/// é outra pessoa.
String chaveAnimacaoLogin(int usuarioId, {String? base}) =>
    chaveDoUsuario(metaAnimacaoLogin, usuarioId, base: base);

/// Preferência do aviso "AMBIENTE: PRODUÇÃO" na faixa do topo ("0" = faixa lisa; padrão: à mostra).
/// É de cada usuário, como a da animação. O aviso de homologação aparece sempre.
const metaTarjaProducao = 'ui.tarja_producao';

/// Chave de uma preferência do usuário [usuarioId] guardada neste computador ([prefixo], como
/// `ui.animacao_login`). No modo cliente, leva um resumo da base do servidor.
String chaveDoUsuario(String prefixo, int usuarioId, {String? base}) {
  final servidor = base ?? (Nucleo.modoCliente ? Nucleo.baseServidor : null);
  if (servidor == null || servidor.isEmpty) {
    return '$prefixo.u$usuarioId';
  }
  final resumo = sha256
      .convert(utf8.encode(servidor))
      .toString()
      .substring(0, 12);
  return '$prefixo.$resumo.u$usuarioId';
}

/// A animação do login está ligada para o usuário [usuarioId] (padrão: ligada).
Future<bool> animacaoLoginLigada(int usuarioId, {String? base}) async {
  try {
    final propria = await Preferencias.ler(
      chaveAnimacaoLogin(usuarioId, base: base),
    );
    if (propria.isNotEmpty) return propria != '0';
    return await Preferencias.ler(metaAnimacaoLogin) != '0';
  } catch (_) {
    return true; // Sem a preferência gravada: anima (é o padrão).
  }
}

/// Centro do corpo redondo do baiacu, em fração da imagem. As PNGs saem de
/// assets/images/puffer.svg (corpo = sem o grupo "espinhos"), com o desenho ajustado à largura
/// e centrado na altura; o centro é (363; 300,61) mm do SVG. O corpo estufa a partir dele.
const _centroCorpo = Alignment(0.5780 * 2 - 1, 0.5148 * 2 - 1);

/// Os 16 espinhos do grupo "espinhos" de assets/images/puffer.svg (628,08 × 582,6 mm): ângulo em
/// graus a partir do centro do corpo e comprimento em mm. Todos começam na borda do corpo
/// (raio 220,81) e seguem em linha reta para fora, com traço de 24 mm e ponta redonda.
const _larguraSvg = 628.08, _alturaSvg = 582.6, _raioCorpo = 220.81;
const _espinhosSvg = <(double, double)>[
  (-150, 49.17),
  (-135, 24.77),
  (-90, 49.17),
  (-75, 24.77),
  (-60, 49.17),
  (-45, 24.77),
  (-30, 49.17),
  (30, 49.17),
  (45, 24.77),
  (60, 49.17),
  (75, 24.77),
  (90, 49.17),
  (105, 24.77),
  (120, 49.17),
  (135, 24.77),
  (150, 49.17),
];

/// Desenha os espinhos com [saida] de 0 a 1. Cada espinho é só a parte que aparece fora do
/// contorno do corpo, do mesmo tamanho da imagem: em 0, encostado no contorno, igual à imagem;
/// até 1, se solta do peixe e se afasta em linha reta, abrindo um vão entre ele e o corpo.
class _PintorEspinhos extends CustomPainter {
  const _PintorEspinhos(this.saida);

  final double saida;

  /// Traço dos espinhos e do contorno do corpo, em mm do SVG.
  static const _traco = 24.0;

  @override
  void paint(Canvas canvas, Size size) {
    final k = size.width / _larguraSvg;
    final centro = Offset(
      363 * k,
      300.61 * k + (size.height - _alturaSvg * k) / 2,
    );
    // Borda de fora do contorno do corpo, que estufa 5% como a imagem do corpo.
    final contorno = (_raioCorpo + _traco / 2) * (1 + 0.05 * saida);
    final vao = 0.2 * _raioCorpo * saida;
    final pincel = Paint()
      ..color = Colors.black
      ..strokeWidth = _traco * k
      ..strokeCap = StrokeCap.round;
    // Raiz do espinho, de ponta reta e enfiada por baixo do contorno (que o corpo cobre). Na
    // imagem, o espinho sai de dentro do contorno; a ponta redonda sozinha, encostada nele,
    // deixava dois "dentes" de fundo na junção, e o espinho parecia não ter voltado inteiro.
    // A raiz encolhe enquanto o vão abre e some quando o espinho já se soltou.
    final raiz = math.max(0.0, _traco / 2 - vao);
    final pincelRaiz = Paint()
      ..color = Colors.black
      ..strokeWidth = _traco * k
      ..strokeCap = StrokeCap.butt;
    for (final (graus, comprimento) in _espinhosSvg) {
      final angulo = graus * math.pi / 180;
      final direcao = Offset(math.cos(angulo), math.sin(angulo));
      // A ponta redonda soma meio traço em cada lado: a parte visível vai de [contorno + vao]
      // até [contorno + vao + comprimento], como a parte de fora do espinho na imagem.
      final dentro = contorno + vao + _traco / 2;
      final fora = dentro + math.max(0.0, comprimento - _traco);
      if (raiz > 0) {
        canvas.drawLine(
          centro + direcao * ((contorno - _traco / 2) * k),
          centro + direcao * ((contorno + raiz) * k),
          pincelRaiz,
        );
      }
      canvas.drawLine(
        centro + direcao * (dentro * k),
        centro + direcao * (fora * k),
        pincel,
      );
    }
  }

  @override
  bool shouldRepaint(_PintorEspinhos antigo) => antigo.saida != saida;
}

/// Proporções de puffer_crown.svg (a arte do baiacu com a coroa, do Baiacu NFS-e Server, que fica
/// em extras\baiacu, fora do pacote do programa):
/// a altura em relação à largura e onde começa o baiacu, que ocupa a largura inteira. A coroa
/// sozinha (puffer_coroa.svg) é o mesmo desenho sem o baiacu.
const _alturaComCoroa = 85326.39 / 77233.4;
const _topoDoBaiacu = 0.1411;

/// As três pedras da coroa (centro, em fração da largura do desenho, nos dois eixos) e o
/// centro do brilho dourado atrás dela, medidos em puffer_coroa.svg.
const _pedrasDaCoroa = <Offset>[
  Offset(0.186, 0.249),
  Offset(0.425, 0.060),
  Offset(0.729, 0.061),
];
const _centroDaCoroa = Offset(0.46, 0.25);

/// O brilho da coroa no login do servidor, com [t] de 0 a 1: um halo dourado atrás dela e uma
/// faísca em cada pedra, uma depois da outra.
class _PintorBrilho extends CustomPainter {
  const _PintorBrilho(this.t, {required this.halo});

  final double t;

  /// O halo vai atrás do baiacu; as faíscas, por cima da coroa.
  final bool halo;

  /// 0 → 1 → 0 entre [inicio] e [inicio + duracao].
  static double _pulso(double t, double inicio, double duracao) {
    final x = (t - inicio) / duracao;
    if (x <= 0 || x >= 1) return 0;
    return math.sin(x * math.pi);
  }

  @override
  void paint(Canvas canvas, Size size) {
    final w = size.width;
    if (halo) {
      _halo(canvas, w);
      return;
    }
    _faiscas(canvas, w);
  }

  void _halo(Canvas canvas, double w) {
    final halo = _pulso(t, 0, 1);
    if (halo > 0) {
      final centro = _centroDaCoroa * w;
      final raio = 0.48 * w;
      canvas.drawCircle(
        centro,
        raio,
        Paint()
          ..shader = RadialGradient(
            colors: [
              const Color(0xFFFFD54F).withValues(alpha: 0.75 * halo),
              const Color(0xFFFFE082).withValues(alpha: 0.30 * halo),
              const Color(0x00FFE082),
            ],
            stops: const [0, 0.45, 1],
          ).createShader(Rect.fromCircle(center: centro, radius: raio)),
      );
    }
  }

  void _faiscas(Canvas canvas, double w) {
    for (final (i, pedra) in _pedrasDaCoroa.indexed) {
      final s = _pulso(t, 0.18 + 0.16 * i, 0.42);
      if (s <= 0) continue;
      final c = pedra * w;
      final r = 0.085 * w * s;
      // Estrela de quatro pontas, girando um pouco enquanto acende e apaga.
      canvas.save();
      canvas.translate(c.dx, c.dy);
      canvas.rotate(0.6 * s);
      final estrela = Path()
        ..moveTo(0, -r)
        ..quadraticBezierTo(0, 0, r, 0)
        ..quadraticBezierTo(0, 0, 0, r)
        ..quadraticBezierTo(0, 0, -r, 0)
        ..quadraticBezierTo(0, 0, 0, -r)
        ..close();
      canvas.drawPath(
        estrela,
        Paint()
          ..color = const Color(0xFFFFC107).withValues(alpha: 0.55 * s)
          ..maskFilter = MaskFilter.blur(BlurStyle.normal, 0.03 * w),
      );
      canvas.drawPath(
        estrela,
        Paint()..color = const Color(0xFFFFFDF2).withValues(alpha: s),
      );
      canvas.restore();
    }
  }

  @override
  bool shouldRepaint(_PintorBrilho antigo) =>
      antigo.t != t || antigo.halo != halo;
}

/// O reflexo que atravessa a coroa (só onde há coroa) enquanto ela brilha.
Widget _reflexoNaCoroa(Widget coroa, double t) {
  // Faixa clara inclinada, da esquerda para a direita, entre 10% e 75% da animação.
  final x = ((t - 0.10) / 0.65).clamp(0.0, 1.0);
  if (x <= 0 || x >= 1) return coroa;
  final c = -0.35 + 1.7 * x;
  return ShaderMask(
    blendMode: BlendMode.srcATop,
    shaderCallback: (area) => LinearGradient(
      begin: Alignment.topLeft,
      end: Alignment.bottomRight,
      colors: const [Color(0x00FFFFFF), Color(0xD9FFFBEA), Color(0x00FFFFFF)],
      stops: [
        (c - 0.16).clamp(0.0, 1.0),
        c.clamp(0.0, 1.0),
        (c + 0.16).clamp(0.0, 1.0),
      ],
    ).createShader(area),
    child: coroa,
  );
}

/// O dia que decide a touca (os testes trocam).
DateTime Function() relogioDaTouca = DateTime.now;

/// O baiacu usa touca de Papai Noel na semana do Natal de 2026, até o dia 26 inclusive.
bool get _comTouca {
  final agora = relogioDaTouca();
  return !agora.isBefore(DateTime(2026, 12, 21)) && agora.isBefore(DateTime(2026, 12, 27));
}

/// O quadro da touca é um quadrado da largura do baiacu, que começa esta fração acima dele.
const _acimaDoBaiacu = 192 / 512;

/// A touca, para pôr por cima do baiacu; com [coroa], a que vai atrás da coroa do servidor.
Widget _touca({bool coroa = false}) =>
    SvgPicture.asset('assets/images/puffer_touca${coroa ? '_coroa' : ''}.svg');

/// O baiacu solto, sem moldura. Com [espinhos] (0 a 1), desenha as duas camadas: os espinhos
/// saem para fora conforme o valor e o corpo estufa um pouco. Com [coroa], é o do servidor:
/// a coroa fica por cima e sobe um pouco junto com os espinhos. A touca do Natal faz o mesmo.
class _MarcaBaiacu extends StatelessWidget {
  const _MarcaBaiacu({
    this.tamanho = 132,
    this.espinhos,
    this.brilho,
    this.coroa = false,
  });

  final double tamanho;
  final Animation<double>? espinhos;

  /// Só com [coroa]: de 0 a 1, a coroa brilha (halo, reflexo e faíscas nas pedras).
  final Animation<double>? brilho;
  final bool coroa;

  Widget _imagem(String nome) => Image.asset(
    'assets/images/$nome.png',
    width: tamanho,
    height: tamanho,
    filterQuality: FilterQuality.medium,
    gaplessPlayback: true,
  );

  @override
  Widget build(BuildContext context) {
    // O que o baiacu usa na cabeça sobe um pouco enquanto os espinhos saem.
    final t = espinhos;
    Widget naCabeca(Widget desenho) => t == null
        ? desenho
        : AnimatedBuilder(
            animation: t,
            builder: (context, filho) => Transform.translate(
              offset: Offset(0, -0.05 * tamanho * t.value),
              child: filho,
            ),
            child: desenho,
          );
    // Sai para cima do quadro do baiacu: a tela fica com as mesmas medidas com e sem ela.
    Widget touca(double topo) => Positioned(
      left: 0,
      top: topo - tamanho * _acimaDoBaiacu,
      width: tamanho,
      height: tamanho,
      child: naCabeca(_touca(coroa: coroa)),
    );
    if (!coroa) {
      return _comTouca
          ? Stack(clipBehavior: Clip.none, children: [_baiacu(), touca(0)])
          : _baiacu();
    }
    final b = brilho;
    final svgCoroa = SvgPicture.asset(
      'assets/images/puffer_coroa.svg',
      width: tamanho,
    );
    final Widget desenhoCoroa = b == null
        ? svgCoroa
        : AnimatedBuilder(
            animation: b,
            builder: (context, filho) => b.value == 0
                ? filho!
                : Stack(
                    clipBehavior: Clip.none,
                    children: [
                      _reflexoNaCoroa(filho!, b.value),
                      Positioned.fill(
                        child: CustomPaint(
                          painter: _PintorBrilho(b.value, halo: false),
                        ),
                      ),
                    ],
                  ),
            child: svgCoroa,
          );
    return SizedBox(
      width: tamanho,
      height: tamanho * _alturaComCoroa,
      child: Stack(
        clipBehavior: Clip.none,
        children: [
          if (b != null)
            Positioned(
              left: 0,
              top: 0,
              width: tamanho,
              height: tamanho,
              child: AnimatedBuilder(
                animation: b,
                builder: (context, _) => b.value == 0
                    ? const SizedBox.shrink()
                    : CustomPaint(painter: _PintorBrilho(b.value, halo: true)),
              ),
            ),
          Positioned(
            left: 0,
            top: tamanho * _topoDoBaiacu,
            width: tamanho,
            height: tamanho,
            child: _baiacu(),
          ),
          if (_comTouca) touca(tamanho * _topoDoBaiacu),
          Positioned(left: 0, top: 0, width: tamanho, child: naCabeca(desenhoCoroa)),
        ],
      ),
    );
  }

  Widget _baiacu() {
    final t = espinhos;
    if (t == null) return _imagem('puffer');
    final inteiro = _imagem('puffer');
    final corpo = _imagem('puffer_corpo');
    // Parado, a imagem original; durante a animação, o corpo sem espinhos e os espinhos
    // desenhados por baixo dele, que se soltam e voltam.
    return AnimatedBuilder(
      animation: t,
      builder: (context, _) => t.value == 0
          ? inteiro
          : Stack(
              clipBehavior: Clip.none,
              children: [
                CustomPaint(
                  size: Size.square(tamanho),
                  painter: _PintorEspinhos(t.value),
                ),
                Transform.scale(
                  scale: 1 + 0.05 * t.value,
                  alignment: _centroCorpo,
                  child: corpo,
                ),
              ],
            ),
    );
  }
}

/// Marca da tela de acesso do modo cliente: três baiacus (os computadores) ligados ao baiacu de
/// coroa do servidor por linhas verdes tracejadas, como no mapa do painel do servidor. As linhas
/// andam dos computadores para o servidor e se juntam na frente dele. Ocupa a largura que recebe
/// (o editor de layout ajusta), com a altura proporcional.
class MarcaClienteServidor extends StatefulWidget {
  const MarcaClienteServidor({super.key});

  /// Tamanho de cada baiacu, em fração da largura: o do servidor e o dos computadores.
  static const _fracaoServidor = 0.34;
  static const _fracaoCliente = 0.22;

  /// Os computadores: posição à esquerda e distância vertical da linha do meio, em fração da
  /// largura (o de cima, o do meio, mais à esquerda, e o de baixo).
  static const _clientes = <(double, double)>[
    (0.21, -0.13),
    (0.0, 0.0),
    (0.29, 0.13),
  ];

  /// Onde as linhas de cima e de baixo começam a descer até a do meio (fração da largura).
  static const _juncao = 0.52;

  /// Boca do baiacu na altura do desenho (fração do lado do SVG, a partir do topo) e na
  /// largura (a partir da esquerda, com o baiacu olhando para a direita).
  static const _alturaBoca = 0.5148;
  static const _frenteBoca = 0.98;

  /// Altura em relação à largura: o baiacu de coroa ou o computador de baixo, o que for mais
  /// baixo.
  static double get proporcao {
    final meio = _linhaDoMeio(1);
    final servidor = _fracaoServidor * _alturaComCoroa;
    final cliente =
        meio + _clientes.last.$2 + _fracaoCliente * (1 - _alturaBoca);
    return math.max(servidor, cliente);
  }

  /// Altura da linha do meio (a boca do baiacu de coroa) para a largura [largura].
  static double _linhaDoMeio(double largura) =>
      largura * _fracaoServidor * (_topoDoBaiacu + _alturaBoca);

  /// As linhas andam. Nos testes de widget ficam paradas (uma animação sem fim não deixa a tela
  /// assentar); um teste pode ligá-las.
  static bool animar =
      kIsWeb || !Platform.environment.containsKey('FLUTTER_TEST');

  @override
  State<MarcaClienteServidor> createState() => _MarcaClienteServidorState();
}

class _MarcaClienteServidorState extends State<MarcaClienteServidor>
    with SingleTickerProviderStateMixin {
  /// Fase do tracejado, de 0 a [_PintorLigacao.ciclo].
  final _fase = ValueNotifier<double>(0);
  late final Ticker _relogio = createTicker(_animar);
  Duration _ultimoQuadro = Duration.zero;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Com o Windows pedindo menos animação, as linhas ficam paradas.
    final parar =
        !MarcaClienteServidor.animar ||
        (MediaQuery.maybeDisableAnimationsOf(context) ?? false);
    if (parar && _relogio.isActive) {
      _relogio.stop();
    } else if (!parar && !_relogio.isActive) {
      _ultimoQuadro = Duration.zero;
      _relogio.start();
    }
  }

  void _animar(Duration tempo) {
    // Cerca de 30 quadros por segundo bastam para o movimento e poupam o processador.
    if (tempo - _ultimoQuadro < const Duration(milliseconds: 33)) return;
    _ultimoQuadro = tempo;
    const volta = 520; // ms para o tracejado andar um traço e um vão
    _fase.value = (tempo.inMilliseconds % volta) / volta * _PintorLigacao.ciclo;
  }

  @override
  void dispose() {
    _relogio.dispose();
    _fase.dispose();
    super.dispose();
  }

  /// Desenhado em alta resolução e reduzido: direto no tamanho pequeno, o contorno serrilha.
  static Widget _baiacu(double tamanho) =>
      IconeSvgSuave('assets/images/puffer.svg', tamanho: tamanho);

  /// A touca do Natal de um baiacu que começa em ([esquerda], [topo]).
  static Widget _toucaEm(double esquerda, double topo, double tamanho, {bool coroa = false}) =>
      Positioned(
        left: esquerda,
        top: topo - tamanho * _acimaDoBaiacu,
        width: tamanho,
        height: tamanho,
        child: _touca(coroa: coroa),
      );

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, limites) {
      final largura = limites.maxWidth.isFinite ? limites.maxWidth : 300.0;
      final servidor = largura * MarcaClienteServidor._fracaoServidor;
      final cliente = largura * MarcaClienteServidor._fracaoCliente;
      final meio = MarcaClienteServidor._linhaDoMeio(largura);
      // A frente da boca do baiacu de coroa (ele olha para a esquerda).
      final chegada = largura - servidor * MarcaClienteServidor._frenteBoca;
      final linhas = <List<Offset>>[];
      final peixes = <Widget>[];
      for (final (x, dy) in MarcaClienteServidor._clientes) {
        final esquerda = largura * x;
        final boca = meio + largura * dy;
        final saida = Offset(
          esquerda + cliente * MarcaClienteServidor._frenteBoca,
          boca,
        );
        linhas.add([
          saida,
          if (dy != 0) Offset(largura * MarcaClienteServidor._juncao, boca),
          Offset(chegada, meio),
        ]);
        final topo = boca - cliente * MarcaClienteServidor._alturaBoca;
        peixes.add(Positioned(left: esquerda, top: topo, child: _baiacu(cliente)));
        if (_comTouca) peixes.add(_toucaEm(esquerda, topo, cliente));
      }
      return SizedBox(
        width: largura,
        height: largura * MarcaClienteServidor.proporcao,
        child: Stack(
          clipBehavior: Clip.none,
          children: [
            Positioned.fill(
              child: CustomPaint(painter: _PintorLigacao(_fase, linhas)),
            ),
            ...peixes,
            // O baiacu do servidor, com a coroa, de frente para os computadores.
            Positioned(
              right: 0,
              top: 0,
              width: servidor,
              height: servidor * _alturaComCoroa,
              child: Transform.flip(
                flipX: true,
                child: Stack(
                  clipBehavior: Clip.none,
                  children: [
                    Positioned(
                      left: 0,
                      top: servidor * _topoDoBaiacu,
                      child: _baiacu(servidor),
                    ),
                    if (_comTouca) _toucaEm(0, servidor * _topoDoBaiacu, servidor, coroa: true),
                    Positioned(
                      left: 0,
                      top: 0,
                      width: servidor,
                      child: SvgPicture.asset(
                        'assets/images/puffer_coroa.svg',
                        width: servidor,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
        ),
      );
    },
  );
}

/// As linhas tracejadas dos computadores até o servidor, andando na direção dele. Mesmo verde,
/// traço e vão das ligações do mapa do painel do servidor.
class _PintorLigacao extends CustomPainter {
  _PintorLigacao(this.fase, this.linhas) : super(repaint: fase);

  final ValueNotifier<double> fase;

  /// Cada linha: os pontos, do computador ao servidor.
  final List<List<Offset>> linhas;

  static const traco = 6.0;
  static const ciclo = 11.0;
  static const _verde = Color(0xFF22A35A);

  @override
  void paint(Canvas canvas, Size size) {
    final pincel = Paint()
      ..color = _verde
      ..strokeWidth = 2.2
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    for (final pontos in linhas) {
      final caminho = Path()..moveTo(pontos.first.dx, pontos.first.dy);
      for (final (i, p) in pontos.indexed.skip(1)) {
        final antes = pontos[i - 1];
        if (antes.dy == p.dy) {
          caminho.lineTo(p.dx, p.dy);
        } else {
          // A voltinha suave das ligações do mapa do servidor: uma curva em S que sai e chega
          // na horizontal.
          final dx = (p.dx - antes.dx) * 0.5;
          caminho.cubicTo(antes.dx + dx, antes.dy, p.dx - dx, p.dy, p.dx, p.dy);
        }
      }
      for (final medida in caminho.computeMetrics()) {
        for (var d = fase.value - ciclo; d < medida.length; d += ciclo) {
          final inicio = math.max(0.0, d);
          final fim = math.min(medida.length, d + traco);
          if (fim > inicio) {
            canvas.drawPath(medida.extractPath(inicio, fim), pincel);
          }
        }
      }
    }
  }

  @override
  bool shouldRepaint(_PintorLigacao antigo) =>
      antigo.fase != fase || '${antigo.linhas}' != '$linhas';
}

/// "Baiacu NFS-e", com o NFS-e em laranja: "Baiacu NFS-e Server" no painel do servidor e
/// "Baiacu NFS-e Cliente" no Modo Cliente e no navegador, a última palavra na cor do "Baiacu".
Widget _tituloMarca(
  BuildContext context, {
  bool servidor = false,
  bool cliente = false,
}) {
  final cor = TextStyle(color: Theme.of(context).colorScheme.onSurface);
  return Text.rich(
    TextSpan(
      children: [
        TextSpan(text: 'Baiacu ', style: cor),
        const TextSpan(
          text: 'NFS-e',
          style: TextStyle(color: _corLaranja),
        ),
        if (servidor)
          TextSpan(text: ' Server', style: cor)
        else if (cliente)
          TextSpan(text: ' Cliente', style: cor),
      ],
    ),
    style: const TextStyle(fontSize: 28, fontWeight: FontWeight.w800),
  );
}

Widget cartaoAcesso({
  required double largura,
  required double espaco,
  required List<Widget> itens,
  double? altura,
  bool ajustarAltura = false,
  Widget? rodape,
  bool marca = true,
  double tamanhoMarca = 88,
  String? idLayout,
}) {
  return Builder(
    builder: (context) {
      final ajuste = ajusteLayout(context, idLayout);
      final alturaCartao = (ajustarAltura ? ajuste.altura : null) ?? altura;
      final conteudo = idLayout == null
          ? Builder(
              builder: (context) => Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.center,
                spacing: espaco,
                children: [
                  if (marca) _MarcaBaiacu(tamanho: tamanhoMarca),
                  ...itensVisiveisLayout(context, itens),
                ],
              ),
            )
          : col(
              [
                if (marca)
                  ElementoLayoutGenerico(
                    idLayout: '$idLayout.marca',
                    width: tamanhoMarca,
                    height: tamanhoMarca,
                    textoOriginal: 'Marca do Baiacu',
                    child: _MarcaBaiacu(tamanho: tamanhoMarca),
                  ),
                ...itens,
              ],
              idLayout: '$idLayout.conteudo',
              espaco: espaco,
              cruzado: CrossAxisAlignment.center,
              justa: true,
            );
      final cartao = Container(
        width: ajuste.largura ?? largura,
        height: alturaCartao,
        padding: EdgeInsets.fromLTRB(32, 28, 32, rodape == null ? 30 : 16),
        decoration: BoxDecoration(
          color: Colors.white,
          borderRadius: BorderRadius.circular(20),
          border: Border.all(color: const Color(0xFFE8E8F0)),
          boxShadow: const [
            BoxShadow(
              color: Color(0x14000000),
              blurRadius: 32,
              offset: Offset(0, 12),
            ),
          ],
        ),
        // Sem altura definida, o cartão com rodapé fica do tamanho do conteúdo; se a janela
        // não comportar, só o conteúdo rola e o rodapé continua à vista.
        child: rodape != null
            ? Column(
                mainAxisSize: alturaCartao == null
                    ? MainAxisSize.min
                    : MainAxisSize.max,
                spacing: espaco,
                children: [
                  Flexible(
                    fit: alturaCartao == null ? FlexFit.loose : FlexFit.tight,
                    child: Rolagem(justa: true, child: conteudo),
                  ),
                  rodape,
                ],
              )
            : alturaCartao == null
            ? conteudo
            : Rolagem(justa: true, child: conteudo),
      );
      if (idLayout == null) return cartao;
      return alvoLayout(
        context,
        cartao,
        id: idLayout,
        nome: 'Cartão',
        tipo: 'grupo',
        grupo: true,
        propriedades: {'somenteLargura': !ajustarAltura},
      );
    },
  );
}

// ------------------------------------------------------------------------------------- //
// Login
// ------------------------------------------------------------------------------------- //
class LoginBaiacu extends StatefulWidget {
  const LoginBaiacu({
    super.key,
    this.aoEntrar,
    this.aoRedefinir,
    this.entrarNoServidor,
    this.entrarNoPainel,
    this.mensagem = '',
    this.mensagemDeEspera = false,
    this.ocupado = false,
    this.coroa = false,
    this.cliente = false,
  });

  final ValueChanged<Usuario>? aoEntrar;
  final VoidCallback? aoRedefinir;

  /// Login do modo cliente: confere usuário e senha no servidor e, antes de abrir o programa,
  /// chama `comemorar` com o usuário aceito (a mesma animação do modo normal).
  final Future<void> Function(
    String login,
    String senha,
    Future<void> Function(Usuario usuario) comemorar,
  )?
  entrarNoServidor;

  /// Login do painel do servidor: confere usuário e senha e, se deu certo, devolve o que abre
  /// o painel. O baiacu comemora (coroa e espinhos) antes de abrir.
  final Future<VoidCallback?> Function(String login, String senha)?
  entrarNoPainel;
  final String mensagem;

  /// A [mensagem] é de espera ("Conectando ao servidor…", serviço iniciando), não de erro: sai
  /// em cinza. Os erros continuam em vermelho.
  final bool mensagemDeEspera;
  final bool ocupado;

  /// Login do painel do Baiacu NFS-e Server: o baiacu de coroa e o nome do servidor.
  final bool coroa;

  /// Login do modo cliente: "Baiacu NFS-e Cliente" no nome.
  final bool cliente;

  @override
  State<LoginBaiacu> createState() => _LoginState();
}

class _LoginState extends State<LoginBaiacu> with TickerProviderStateMixin {
  final _login = TextEditingController();
  // Login certo: os espinhos saem e voltam (0,7 s) antes de abrir o programa, e o baiacu fica
  // um instante inteiro de novo (o último quadro visto é o desenho original).
  late final _baiacu = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 790),
  );
  late final Animation<double> _espinhos = TweenSequence<double>([
    TweenSequenceItem(
      tween: Tween(
        begin: 0.0,
        end: 1.0,
      ).chain(CurveTween(curve: Curves.easeOutBack)),
      weight: 40,
    ),
    TweenSequenceItem(tween: ConstantTween(1.0), weight: 10),
    TweenSequenceItem(
      tween: Tween(
        begin: 1.0,
        end: 0.0,
      ).chain(CurveTween(curve: Curves.easeInOutCubic)),
      weight: 50,
    ),
    TweenSequenceItem(tween: ConstantTween(0.0), weight: 12),
  ]).animate(_baiacu);

  // Login certo no painel do servidor: a coroa brilha (1,1 s) junto com os espinhos.
  late final _brilho = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1100),
  );
  final _senha = TextEditingController();
  final _focoSenha = FocusNode();
  String _erro = '';
  bool _entrando = false;

  @override
  void dispose() {
    _login.dispose();
    _senha.dispose();
    _focoSenha.dispose();
    _baiacu.dispose();
    _brilho.dispose();
    super.dispose();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // O corpo sem espinhos já carregado: a troca do desenho não pisca na hora da animação.
    precacheImage(const AssetImage('assets/images/puffer_corpo.png'), context);
  }

  /// Os espinhos saem e voltam. Pula se o [usuario] desligou a animação em Configurações ›
  /// Personalização, ou se o Windows pede menos animação. Sem usuário (painel do servidor, que
  /// não guarda a preferência), anima sempre.
  Future<void> _comemorar([Usuario? usuario]) async {
    if (!mounted || (MediaQuery.maybeDisableAnimationsOf(context) ?? false)) {
      return;
    }
    if (usuario != null && !await animacaoLoginLigada(usuario.id)) return;
    if (!mounted) return;
    try {
      await Future.wait([
        _baiacu.forward(from: 0).orCancel,
        if (widget.coroa) _brilho.forward(from: 0).orCancel,
      ]);
    } on TickerCanceled {
      // A tela saiu antes do fim: segue o login.
    }
  }

  Future<void> _entrar() async {
    if (_entrando || widget.ocupado) return;
    _entrando = true;
    try {
      if (widget.entrarNoPainel case final entrar?) {
        final senha = _senha.text;
        _senha.clear();
        final abrir = await entrar(_login.text, senha);
        if (abrir == null) {
          if (mounted) _focoSenha.requestFocus();
          return;
        }
        try {
          if (mounted) await _comemorar();
        } finally {
          // Abre o painel mesmo se a tela sair no meio da animação.
          abrir();
        }
        return;
      }
      if (widget.entrarNoServidor case final entrar?) {
        final senha = _senha.text;
        _senha.clear();
        await entrar(_login.text, senha, _comemorar);
        if (mounted) _focoSenha.requestFocus();
        return;
      }
      final r = await Nucleo.chamar<Map<String, dynamic>?>('usuarios.entrar', {
        'login': _login.text,
        'senha': _senha.text,
      });
      if (!mounted) return;
      if (r == null) {
        _registrar(
          'warning',
          "Tentativa de login falhou para '${_login.text}'",
        );
        setState(() {
          _erro = 'Usuário ou senha inválidos.';
          _senha.text = '';
        });
        _focoSenha.requestFocus(); // volta o foco ao campo de senha
        return;
      }
      final u = Usuario.deJson(r);
      await Nucleo.chamar<Object?>('registro.definir_usuario', {
        'operador_id': u.id,
      });
      _registrar(
        'info',
        "Login: #${u.id} ${u.login} '${u.nome}' (nível ${u.nivel})",
      );
      setState(() => _erro = '');
      await _comemorar(u);
      if (!mounted) return;
      widget.aoEntrar?.call(u);
    } finally {
      _entrando = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    // Também é o cartão de login do Modo Cliente; o editor de layout ajusta largura e altura.
    final cartao = cartaoAcesso(
      idLayout: 'Cartao.acesso.login',
      ajustarAltura: true,
      largura: 400,
      espaco: 14,
      marca: false,
      itens: [
        // Com a coroa, o desenho é mais alto: um pouco mais estreito, o cartão fica igual.
        _MarcaBaiacu(
          espinhos: _espinhos,
          brilho: widget.coroa ? _brilho : null,
          coroa: widget.coroa,
          tamanho: widget.coroa ? 120 : 132,
        ),
        Builder(
          builder: (context) => _tituloMarca(
            context,
            servidor: widget.coroa,
            cliente: widget.cliente,
          ),
        ),
        texto(
          'Entre com seu usuário e senha.',
          cor: Colors.grey[600],
          idLayout: 'Acesso.texto2',
        ),
        const SizedBox(height: 2),
        CampoTexto(
          controle: _login,
          // Logins são só letras: o que não é letra nem entra no campo.
          mascara: mascaraLogin,
          maximo: loginMax,
          ocultarContador: true,
          rotulo: 'Usuário',
          largura: TamanhosAcesso.campoUsuario.largura,
          focoInicial: true,
          desabilitado: widget.ocupado,
          altura: TamanhosAcesso.campoUsuario.altura,
          idLayout: 'TamanhosAcesso.campoUsuario',
        ),
        CampoTexto(
          controle: _senha,
          rotulo: 'Senha',
          largura: TamanhosAcesso.campoSenha.largura,
          senha: true,
          revelarSenha: true,
          foco: _focoSenha,
          aoEnviar: (_) => _entrar(),
          desabilitado: widget.ocupado,
          altura: TamanhosAcesso.campoSenha.altura,
          idLayout: 'TamanhosAcesso.campoSenha',
        ),
        texto(
          widget.mensagem.isEmpty ? _erro : widget.mensagem,
          cor: widget.mensagem.isNotEmpty && widget.mensagemDeEspera
              ? Colors.grey[600]
              : Colors.red[600],
          idLayout: 'Acesso.texto3',
        ),
        // mais alto que o padrão (~40): botão encorpado
        BotaoInflavel(
          rotulo: 'Entrar',
          icone: Icons.login,
          aoApertar: _entrar,
          largura: TamanhosAcesso.botaoGeral.largura,
          altura: TamanhosAcesso.botaoGeral.altura,
          idLayout: 'TamanhosAcesso.botaoGeral',
        ),
      ],
    );
    // Recuperação de acesso FORA do cartão, no canto INFERIOR ESQUERDO da tela: redefine
    // senha/login/nome do MASTER mediante a SENHA MESTRA.
    final redefinir = ElementoLayoutGenerico(
      width: TamanhosAcesso.botaoAcao.largura,
      height: TamanhosAcesso.botaoAcao.altura,
      child: TextButton(
        onPressed: widget.aoRedefinir,
        onLongPress: () {},
        onHover: (_) {},
        clipBehavior: Clip.none,
        child: Row(
          mainAxisSize: MainAxisSize.min,
          spacing: 6,
          children: [
            const Icon(Icons.key, size: 16),
            texto(
              'Redefinir usuário master',
              tamanho: Letra.apoio,
              idLayout: 'Acesso.texto4',
            ),
          ],
        ),
      ),
      idLayout: 'TamanhosAcesso.botaoAcao',
    );
    return Stack(
      clipBehavior: Clip.hardEdge,
      children: [
        _centro(cartao),
        if (widget.aoRedefinir != null)
          Positioned(left: 16, bottom: 16, child: redefinir),
      ],
    );
  }
}

// ------------------------------------------------------------------------------------- //
// Arquivo de chaves sumiu ou está corrompido
// ------------------------------------------------------------------------------------- //
/// Aberta SOZINHA quando o dados.key sumiu ou está corrompido: sem ele nenhuma senha de usuário
/// abre o banco, então a SENHA MESTRA abre o dados.db e o arquivo é refeito a partir da cópia
/// guardada dentro dele — todos voltam a entrar com as senhas de sempre.
class _RecuperarChaves extends StatefulWidget {
  const _RecuperarChaves({required this.aoContinuar});

  final VoidCallback aoContinuar;

  @override
  State<_RecuperarChaves> createState() => _RecuperarChavesState();
}

class _RecuperarChavesState extends State<_RecuperarChaves> {
  final _mestra = TextEditingController();
  String _erro = '';

  @override
  void dispose() {
    _mestra.dispose();
    super.dispose();
  }

  Future<void> _aplicar() async {
    final abriu = await Nucleo.chamar<bool>('chaves.destrancar_com_mestra', {
      'senha': _mestra.text,
    });
    if (!mounted) return;
    if (!abriu) {
      _registrar('warning', 'Recriação do dados.key: senha mestra incorreta.');
      setState(() => _erro = 'Senha mestra incorreta.');
      return;
    }
    await Nucleo.chamar<Object?>(
      'banco.trancar',
    ); // o banco só fica aberto depois do login
    _registrar(
      'warning',
      'dados.key recriado a partir do banco com a senha mestra.',
    );
    widget.aoContinuar();
  }

  @override
  Widget build(BuildContext context) {
    return _centro(
      cartaoAcesso(
        largura: 430,
        espaco: 12,
        itens: [
          texto(
            'Arquivo de chaves',
            tamanho: Letra.titulo,
            peso: FontWeight.bold,
            idLayout: 'Acesso.texto5',
          ),
          texto(
            'O arquivo de chaves (dados.key) não foi encontrado ou está corrompido. '
            'Digite a SENHA MESTRA para o sistema recriá-lo a partir do banco. Os '
            'usuários continuam com as mesmas senhas.',
            cor: Colors.grey[700],
            idLayout: 'Acesso.texto6',
          ),
          texto(
            'Os traços (-) da senha mestra são opcionais e maiúsculas/minúsculas não importam.',
            tamanho: Letra.apoio,
            cor: Colors.grey[600],
            idLayout: 'Acesso.texto7',
          ),
          CampoTexto(
            controle: _mestra,
            rotulo: 'Senha mestra',
            largura: TamanhosAcesso.campoSenhaMestra.largura,
            focoInicial: true,
            senha: true,
            revelarSenha: true,
            aoEnviar: (_) => _aplicar(),
            altura: TamanhosAcesso.campoSenhaMestra.altura,
            idLayout: 'TamanhosAcesso.campoSenhaMestra',
          ),
          texto(_erro, cor: Colors.red[600], idLayout: 'Acesso.texto8'),
          SizedBox(
            width: 360,
            child: Row(
              mainAxisAlignment: MainAxisAlignment.end,
              spacing: 10,
              children: [
                BotaoInflavel(
                  rotulo: 'Recriar chaves',
                  icone: Icons.key,
                  aoApertar: _aplicar,
                  largura: TamanhosAcesso.botaoGeral2.largura,
                  altura: TamanhosAcesso.botaoGeral2.altura,
                  idLayout: 'TamanhosAcesso.botaoGeral2',
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

// ------------------------------------------------------------------------------------- //
// Redefinir o master com a senha mestra
// ------------------------------------------------------------------------------------- //
/// Redefine SENHA (e, se informados, LOGIN e NOME) do usuário MASTER mediante a SENHA MESTRA,
/// que abre o banco sem ninguém logado — é o caminho de resgate do sistema.
/// Redefine o master pela senha mestra. Sem [redefinir], usa o banco deste computador; no
/// painel do servidor, [redefinir] manda o pedido ao serviço (que confere a senha nova).
class RedefinirMaster extends StatefulWidget {
  const RedefinirMaster({
    super.key,
    required this.aoVoltar,
    this.redefinir,
    this.coroa = false,
  });

  /// No painel do servidor, o baiacu de coroa.
  final bool coroa;

  final VoidCallback aoVoltar;
  final Future<void> Function({
    required String senhaMestra,
    required String novaSenha,
    required String novoLogin,
    required String novoNome,
  })?
  redefinir;

  @override
  State<RedefinirMaster> createState() => _RedefinirMasterState();
}

class _RedefinirMasterState extends State<RedefinirMaster> {
  final _mestra = TextEditingController();
  final _login = TextEditingController();
  final _nome = TextEditingController();
  final _senha = TextEditingController();
  final _confirma = TextEditingController();
  String _erro = '';

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_tecla);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_tecla);
    for (final c in [_mestra, _login, _nome, _senha, _confirma]) {
      c.dispose();
    }
    super.dispose();
  }

  // Esc = "Voltar".
  bool _tecla(KeyEvent e) {
    if (editorLayoutAtivo) return false;
    if (e is KeyDownEvent && e.logicalKey == LogicalKeyboardKey.escape) {
      widget.aoVoltar();
    }
    return false;
  }

  Future<void> _aplicar() async {
    if (widget.redefinir case final redefinir?) {
      if (_senha.text != _confirma.text) {
        setState(() => _erro = 'As senhas não conferem.');
        return;
      }
      try {
        await redefinir(
          senhaMestra: _mestra.text,
          novaSenha: _senha.text,
          novoLogin: _login.text,
          novoNome: _nome.text,
        );
      } on Exception catch (e) {
        if (mounted) setState(() => _erro = '$e');
        return;
      }
      widget.aoVoltar();
      return;
    }
    final politica = await Nucleo.chamar<String>('usuarios.validar_senha', {
      'senha': _senha.text,
    });
    String erro = '';
    if (politica.isNotEmpty) {
      erro = politica;
    } else if (_senha.text != _confirma.text) {
      erro = 'As senhas não conferem.';
    } else {
      try {
        final u = await Nucleo.chamar<Map<String, dynamic>>(
          'usuarios.redefinir_senha_master',
          {
            'senha_mestra': _mestra.text,
            'nova_senha': _senha.text,
            'novo_login': _login.text,
            'novo_nome': _nome.text,
          },
        );
        _registrar(
          'warning',
          "Usuário master REDEFINIDO via senha mestra (login='${u['login']}').",
        );
      } on ErroNucleo catch (e) {
        erro = e.msg;
      } finally {
        await Nucleo.chamar<Object?>(
          'banco.trancar',
        ); // o banco só fica aberto depois do login
      }
      if (erro.isEmpty) {
        widget.aoVoltar();
        return;
      }
    }
    if (mounted) setState(() => _erro = erro);
  }

  @override
  Widget build(BuildContext context) {
    return _centro(
      cartaoAcesso(
        largura: 430,
        espaco: 12,
        marca: !widget.coroa,
        itens: [
          if (widget.coroa) const _MarcaBaiacu(coroa: true, tamanho: 80),
          texto(
            'Redefinir usuário master',
            tamanho: Letra.titulo,
            peso: FontWeight.bold,
            idLayout: 'Acesso.texto9',
          ),
          texto(
            'Use a SENHA MESTRA (anotada quando o banco foi criado) para redefinir a '
            'senha — e, se quiser, o login e o nome — do master.',
            cor: Colors.grey[700],
            idLayout: 'Acesso.texto10',
          ),
          texto(
            'Os traços (-) da senha mestra são opcionais e maiúsculas/minúsculas não importam. $politicaSenha',
            tamanho: Letra.apoio,
            cor: Colors.grey[600],
            idLayout: 'Acesso.texto11',
          ),
          CampoTexto(
            controle: _mestra,
            rotulo: 'Senha mestra',
            largura: TamanhosAcesso.campoSenhaMestra2.largura,
            senha: true,
            revelarSenha: true,
            focoInicial: true,
            altura: TamanhosAcesso.campoSenhaMestra2.altura,
            idLayout: 'TamanhosAcesso.campoSenhaMestra2',
          ),
          CampoTexto(
            controle: _login,
            rotulo: 'Novo login do master (opcional, só letras)',
            largura:
                TamanhosAcesso.campoNovoLoginDoMasterOpcionalSoLetras.largura,
            maximo: loginMax,
            mascara: mascaraLogin,
            altura:
                TamanhosAcesso.campoNovoLoginDoMasterOpcionalSoLetras.altura,
            idLayout: 'TamanhosAcesso.campoNovoLoginDoMasterOpcionalSoLetras',
          ),
          CampoTexto(
            controle: _nome,
            rotulo: 'Novo nome do master (opcional)',
            mascara: (s) => s.toUpperCase(),
            largura: TamanhosAcesso.campoNovoNomeDoMasterOpcional.largura,
            maximo: nomeMax,
            altura: TamanhosAcesso.campoNovoNomeDoMasterOpcional.altura,
            idLayout: 'TamanhosAcesso.campoNovoNomeDoMasterOpcional',
          ),
          CampoTexto(
            controle: _senha,
            rotulo: 'Nova senha do master',
            largura: TamanhosAcesso.campoNovaSenhaDoMaster.largura,
            senha: true,
            revelarSenha: true,
            altura: TamanhosAcesso.campoNovaSenhaDoMaster.altura,
            idLayout: 'TamanhosAcesso.campoNovaSenhaDoMaster',
          ),
          CampoTexto(
            controle: _confirma,
            rotulo: 'Confirmar nova senha',
            largura: TamanhosAcesso.campoConfirmarNovaSenha.largura,
            senha: true,
            revelarSenha: true,
            aoEnviar: (_) => _aplicar(),
            altura: TamanhosAcesso.campoConfirmarNovaSenha.altura,
            idLayout: 'TamanhosAcesso.campoConfirmarNovaSenha',
          ),
          texto(_erro, cor: Colors.red[600], idLayout: 'Acesso.texto12'),
          SizedBox(
            width: 360,
            child: Row(
              mainAxisAlignment: MainAxisAlignment.end,
              spacing: 10,
              children: [
                ElementoLayoutGenerico(
                  width: TamanhosAcesso.botaoVoltar.largura,
                  height: TamanhosAcesso.botaoVoltar.altura,
                  child: TextButton(
                    onPressed: widget.aoVoltar,
                    onLongPress: () {},
                    onHover: (_) {},
                    clipBehavior: Clip.none,
                    child: Text(
                      ajusteLayout(
                        context,
                        'TamanhosAcesso.botaoVoltar',
                      ).exibir('Voltar'),
                    ),
                  ),
                  idLayout: 'TamanhosAcesso.botaoVoltar',
                  textoOriginal: 'Voltar',
                ),
                ElementoLayoutGenerico(
                  width: TamanhosAcesso.botaoRedefinir.largura,
                  height: TamanhosAcesso.botaoRedefinir.altura,
                  child: FilledButton.icon(
                    onPressed: _aplicar,
                    onLongPress: () {},
                    onHover: (_) {},
                    clipBehavior: Clip.none,
                    icon: const Icon(Icons.key),
                    label: Text(
                      ajusteLayout(
                        context,
                        'TamanhosAcesso.botaoRedefinir',
                      ).exibir('Redefinir'),
                    ),
                  ),
                  idLayout: 'TamanhosAcesso.botaoRedefinir',
                  textoOriginal: 'Redefinir',
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

// ------------------------------------------------------------------------------------- //
// Primeiro acesso
// ------------------------------------------------------------------------------------- //
class _PrimeiroAcesso extends StatefulWidget {
  const _PrimeiroAcesso({required this.aoCriar}) : cenario = null;

  /// O mesmo cartão, já preenchido e desabilitado: é o cenário atrás do popup da senha mestra.
  const _PrimeiroAcesso.cenario(List<String> this.cenario) : aoCriar = null;

  /// (master criado, senha mestra recém-gerada, o cartão — vira o cenário do popup)
  final void Function(Usuario usuario, String senhaMestra, Widget cartao)?
  aoCriar;
  final List<String>? cenario;

  @override
  State<_PrimeiroAcesso> createState() => _PrimeiroAcessoState();
}

class _PrimeiroAcessoState extends State<_PrimeiroAcesso> {
  late final _nome = TextEditingController(text: widget.cenario?[0]);
  late final _login = TextEditingController(text: widget.cenario?[1]);
  late final _senha = TextEditingController(text: widget.cenario?[2]);
  late final _confirma = TextEditingController(text: widget.cenario?[3]);
  String _erro = '';
  bool _criando = false;

  @override
  void dispose() {
    for (final c in [_nome, _login, _senha, _confirma]) {
      c.dispose();
    }
    super.dispose();
  }

  Future<void> _criar() async {
    if (_criando) return;
    _criando = true;
    try {
      var msg =
          await Nucleo.chamar<String>('usuarios.validar_credenciais_novas', {
            'login': _login.text,
            'senha': _senha.text,
            'confirma': _confirma.text,
            'nome': _nome.text,
          });
      if (msg.isEmpty && _nome.text.trim().isEmpty) {
        msg = 'Informe o nome do usuário.';
      }
      if (msg.isNotEmpty) {
        if (mounted) setState(() => _erro = msg);
        return;
      }
      var senhaMestra = '';
      Usuario u;
      try {
        senhaMestra = await Nucleo.chamar<String>('chaves.criar_banco');
        u = Usuario.deJson(
          await Nucleo.chamar<Map<String, dynamic>>('usuarios.criar', {
            'login': _login.text,
            'nome': _nome.text,
            'nivel': 4,
            'senha': _senha.text,
            'criado_por': null,
          }),
        );
      } on ErroNucleo catch (e) {
        _registrar('error', 'Falha no primeiro acesso: ${e.msg}');
        if (senhaMestra.isNotEmpty) {
          // banco recém-nascido e vazio: recomeça do zero
          await Nucleo.chamar<Object?>('chaves.desfazer_criacao');
        }
        if (mounted) setState(() => _erro = e.msg);
        return;
      }
      await Nucleo.chamar<Object?>('registro.definir_usuario', {
        'operador_id': u.id,
      });
      _registrar('info', 'Primeiro acesso: master #${u.id} ${u.login} criado.');
      if (mounted) {
        widget.aoCriar!(
          u,
          senhaMestra,
          _PrimeiroAcesso.cenario([
            _nome.text,
            _login.text,
            _senha.text,
            _confirma.text,
          ]),
        );
      }
    } finally {
      _criando = false;
    }
  }

  Widget _montar({bool desabilitado = false}) {
    return cartaoAcesso(
      largura: 430,
      espaco: 12,
      itens: [
        texto(
          'Primeiro acesso',
          tamanho: Letra.titulo,
          peso: FontWeight.bold,
          idLayout: 'Acesso.texto13',
        ),
        texto(
          'Crie o usuário MASTER do sistema. Este usuário é único e terá acesso ao sistema inteiro',
          cor: Colors.grey[700],
          idLayout: 'Acesso.texto14',
        ),
        texto(
          '$politicaSenha Antes de o sistema abrir será mostrada a senha '
          'mestra de recuperação, para anotar.',
          tamanho: Letra.apoio,
          cor: Colors.grey[600],
          idLayout: 'Acesso.texto15',
        ),
        CampoTexto(
          controle: _nome,
          rotulo: 'Seu nome',
          largura: TamanhosAcesso.campoSeuNome.largura,
          focoInicial: !desabilitado,
          maximo: nomeMax,
          mascara: (s) => s.toUpperCase(),
          desabilitado: desabilitado,
          altura: TamanhosAcesso.campoSeuNome.altura,
          idLayout: 'TamanhosAcesso.campoSeuNome',
        ),
        CampoTexto(
          controle: _login,
          rotulo: 'Usuário (login, só letras)',
          largura: TamanhosAcesso.campoUsuarioLoginSoLetras.largura,
          maximo: loginMax,
          mascara: mascaraLogin,
          desabilitado: desabilitado,
          altura: TamanhosAcesso.campoUsuarioLoginSoLetras.altura,
          idLayout: 'TamanhosAcesso.campoUsuarioLoginSoLetras',
        ),
        CampoTexto(
          controle: _senha,
          rotulo: 'Senha',
          largura: TamanhosAcesso.campoSenha2.largura,
          senha: true,
          revelarSenha: true,
          desabilitado: desabilitado,
          altura: TamanhosAcesso.campoSenha2.altura,
          idLayout: 'TamanhosAcesso.campoSenha2',
        ),
        CampoTexto(
          controle: _confirma,
          rotulo: 'Confirmar senha',
          largura: TamanhosAcesso.campoConfirmarSenha.largura,
          senha: true,
          revelarSenha: true,
          desabilitado: desabilitado,
          altura: TamanhosAcesso.campoConfirmarSenha.altura,
          idLayout: 'TamanhosAcesso.campoConfirmarSenha',
        ),
        texto(_erro, cor: Colors.red[600], idLayout: 'Acesso.texto16'),
        BotaoInflavel(
          rotulo: 'Criar master e entrar',
          icone: Icons.person_add,
          aoApertar: desabilitado ? null : _criar,
          largura: TamanhosAcesso.botaoGeral3.largura,
          altura:
              ajusteLayout(context, TamanhosAcesso.botaoGeral.id).altura ??
              TamanhosAcesso.botaoGeral.altura,
          idLayout: 'TamanhosAcesso.botaoGeral3',
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) =>
      widget.cenario != null ? _montar(desabilitado: true) : _centro(_montar());
}

/// Popup mostrado UMA vez, ANTES de o sistema abrir, quando o banco acaba de nascer (primeiro
/// acesso): a senha mestra foi gerada agora e não fica guardada em lugar nenhum. [fundo] é a
/// tela de onde se veio, que fica só de cenário.
class _PopupSenhaMestra extends StatefulWidget {
  const _PopupSenhaMestra({
    required this.senha,
    required this.fundo,
    required this.aoConcluir,
  });

  final String senha;
  final Widget fundo;
  final VoidCallback aoConcluir;

  @override
  State<_PopupSenhaMestra> createState() => _PopupSenhaMestraState();
}

class _PopupSenhaMestraState extends State<_PopupSenhaMestra> {
  late final _campo = TextEditingController(text: widget.senha);
  bool _copiada = false;
  Timer? _voltaCopiada;

  @override
  void dispose() {
    _voltaCopiada?.cancel();
    _campo.dispose();
    super.dispose();
  }

  Future<void> _copiar() async {
    try {
      await Clipboard.setData(ClipboardData(text: widget.senha));
      if (!mounted) return;
      _voltaCopiada?.cancel();
      _voltaCopiada = Timer(tempoCopiado, () {
        if (mounted) setState(() => _copiada = false);
      });
      setState(() => _copiada = true);
    } catch (e) {
      _registrar('error', 'Falha ao copiar para a área de transferência: $e');
    }
  }

  @override
  Widget build(BuildContext context) {
    final popup = Card(
      child: Container(
        width: 560,
        padding: const EdgeInsets.all(28),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          spacing: 14,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            texto(
              'Proteção do cofre de senhas',
              tamanho: Letra.titulo,
              peso: FontWeight.bold,
              idLayout: 'Acesso.texto17',
            ),
            texto(
              'O banco deste sistema é criptografado por inteiro: cadastros, usuários e '
              'senhas só abrem com a senha de um usuário ou com a senha mestra abaixo.',
              cor: Colors.grey[800],
              idLayout: 'Acesso.texto18',
            ),
            Row(
              spacing: 4,
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [
                Expanded(
                  // A senha mestra nunca vai para o log (trilha da tela).
                  child: ForaDaTrilha(
                    resumo: 'Senha mestra de recuperação: oculta',
                    child: CampoTexto(
                      controle: _campo,
                      rotulo: 'Senha mestra de recuperação',
                      somenteLeitura: true,
                      expandir: true,
                      alinhamento: TextAlign.center,
                      estilo: const TextStyle(
                        fontSize: Letra.senhaMestra,
                        fontWeight: FontWeight.bold,
                        fontFamily: 'Consolas',
                      ),
                      largura:
                          TamanhosAcesso.campoSenhaMestraDeRecuperacao.largura,
                      altura:
                          TamanhosAcesso.campoSenhaMestraDeRecuperacao.altura,
                      idLayout: 'TamanhosAcesso.campoSenhaMestraDeRecuperacao',
                    ),
                  ),
                ),
                ElementoLayoutGenerico(
                  width: TamanhosAcesso.botaoAcao2.largura,
                  height: TamanhosAcesso.botaoAcao2.altura,
                  child: IconButton(
                    onPressed: _copiar,
                    tooltip: _copiada ? 'Copiada' : 'Copiar',
                    icon: Icon(_copiada ? Icons.check : Icons.content_copy),
                  ),
                  idLayout: 'TamanhosAcesso.botaoAcao2',
                ),
              ],
            ),
            texto(
              'Anote e guarde FORA do computador (papel). Ela NÃO será mostrada novamente.',
              peso: FontWeight.bold,
              cor: Colors.red[700],
              idLayout: 'Acesso.texto19',
            ),
            texto(
              textoSenhaMestra,
              tamanho: Letra.apoio,
              cor: Colors.grey[700],
              idLayout: 'Acesso.texto20',
            ),
            Row(
              mainAxisAlignment: MainAxisAlignment.end,
              spacing: 10,
              children: [
                BotaoInflavel(
                  rotulo: 'Anotei, entrar',
                  icone: Icones.confirmar,
                  aoApertar: widget.aoConcluir,
                  altura: TamanhosAcesso.botaoGeral4.altura,
                  largura: TamanhosAcesso.botaoGeral4.largura,
                  idLayout: 'TamanhosAcesso.botaoGeral4',
                ),
              ],
            ),
          ],
        ),
      ),
    );
    return Stack(
      clipBehavior: Clip.hardEdge,
      children: [
        _centro(widget.fundo),
        Container(
          alignment: Alignment.center,
          color: comOpacidade(Colors.black, 0.45),
          // No log, a janela tem nome próprio e não se mistura com a tela de trás.
          child: SecaoNaTrilha(
            chave: 'popup_senha_mestra',
            nome: 'Proteção do cofre de senhas',
            janela: true,
            child: popup,
          ),
        ),
      ],
    );
  }
}
