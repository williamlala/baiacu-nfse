/// Trilha da tela: o log guarda tudo o que aparece para quem usa o programa e tudo o que essa
/// pessoa faz, com o texto que estava na tela.
///
/// - Cada clique, tecla de comando (Enter, Esc, F1…, atalhos fora dos campos), escolha de lista,
///   caixa marcada, aba aberta e campo que recebe o foco vira uma linha: `clique em "Emitir"`.
///   O clique fora dos controles do kit também entra, com o texto que estava sob o ponteiro.
/// - Logo depois de cada ação, de cada resposta do núcleo e de cada janela aberta, a tela é lida
///   (o texto à vista, linha por linha, na ordem em que aparece) e o que mudou desde a última
///   leitura vai para o log: o que apareceu e o que sumiu. Uma janela entra inteira, com o
///   título, ao abrir, e sai com "fechou".
/// - Fica de fora: o valor dos campos de senha, o que estiver dentro de [ForaDaTrilha] (códigos,
///   chaves e o próprio log, que no lugar mostram só um resumo) e as dicas do mouse. CPF, CNPJ
///   e e-mail são mascarados pelo núcleo ao gravar, como no resto do log.
///
/// A leitura só acontece quando algo foi desenhado desde a anterior e no máximo uma vez a cada
/// [_intervalo]. As linhas saem juntas num pedido só ao núcleo (ou à ponte do painel).
///
/// Só grava no nível de log "Debug + trilha da tela" ([gravando]); nos níveis normal e debug,
/// os ganchos voltam na primeira linha e nada é lido nem enviado.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';

/// Para onde vão as linhas: o núcleo (`registro.registrar` com `linhas`) ou a ponte do painel.
typedef DestinoTrilha = Future<void> Function(List<Map<String, String>> linhas);

/// Trecho que não vai para o log como está (senha, código, chave, o próprio log): no lugar
/// dele vai só o [resumo], quando houver.
class ForaDaTrilha extends SingleChildRenderObjectWidget {
  const ForaDaTrilha({super.key, required Widget super.child, this.resumo});
  final String? resumo;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderForaDaTrilha();
}

class _RenderForaDaTrilha extends RenderProxyBox {}

/// Parte da tela que vai para o log com nome próprio: uma janela, a barra do programa. Com
/// [janela], a abertura e o fechamento também vão para o log. [nome] vazio = o texto de
/// [TituloNaTrilha] lá dentro ou, sem ele, a primeira linha.
class SecaoNaTrilha extends SingleChildRenderObjectWidget {
  const SecaoNaTrilha({
    super.key,
    required this.chave,
    this.nome = '',
    this.janela = false,
    required Widget super.child,
  });
  final Object chave;
  final String nome;
  final bool janela;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderSecao(chave, nome, janela);

  @override
  void updateRenderObject(BuildContext context, covariant _RenderSecao r) {
    r
      ..chave = chave
      ..nome = nome
      ..janela = janela;
  }
}

class _RenderSecao extends RenderProxyBox {
  _RenderSecao(this.chave, this.nome, this.janela);
  Object chave;
  String nome;
  bool janela;
}

/// O título de uma [SecaoNaTrilha]: é o nome com que a janela aparece no log.
class TituloNaTrilha extends StatelessWidget {
  const TituloNaTrilha({super.key, required this.child});
  final Widget child;

  @override
  Widget build(BuildContext context) => child;
}

class _Pedaco {
  _Pedaco(this.texto, this.r);
  final String texto;
  final Rect r;
}

/// Uma parte da tela numa leitura.
class _Lido {
  _Lido(this.nome, this.janela);
  String nome;
  final bool janela;
  final pedacos = <_Pedaco>[];
  final titulo = <String>[];
}

/// O que a última leitura viu numa parte da tela.
class _Visto {
  _Visto(this.nome, this.janela, this.linhas);
  final String nome;
  final bool janela;
  final List<String> linhas;
}

abstract final class Trilha {
  static DestinoTrilha? _destino;
  static bool _instalada = false;
  static String _tela = 'Acesso';
  static String _computador = '';

  static const _intervalo = Duration(milliseconds: 400);
  static const _esperaMaxima = Duration(milliseconds: 1500);
  static const _limiteFila = 3000;
  static const _porPedido = 400;
  static const _maxLinhasPorParte = 200;
  static const _maxTexto = 500;

  static final List<Map<String, String>> _fila = [];

  /// Chave interna da fila com a hora em que a linha aconteceu (não vai ao destino).
  static const _em = '_em';

  /// Linha de log que chega ao destino com este atraso leva no texto a hora em que aconteceu:
  /// numa queda do Modo Cliente o servidor a carimbaria com a hora da volta, fora de ordem.
  /// Vale para a fila daqui e para o canal do Modo Cliente, que segura os pedidos na queda.
  static const atrasoAnotado = Duration(seconds: 2);

  static const _marcaAtraso = ' (ocorreu às ';

  /// [msg] com a hora em que aconteceu ([quando]) no fim. Linha vazia ou já anotada fica como
  /// está.
  static String comHoraDoAtraso(String msg, DateTime quando) {
    if (msg.trim().isEmpty || msg.contains(_marcaAtraso)) return msg;
    return '$msg$_marcaAtraso${_hora(quando)})';
  }

  static int _descartadas = 0;
  static Timer? _envio;
  static bool _enviando = false;

  static Timer? _retrato;
  static DateTime? _pedidoDesde;
  static int _quadros = 0;
  static int _quadrosNaLeitura = -1;
  static bool _avisouLentidao = false;

  static final Map<Object, _Visto> _vistos = {};
  static int _acoes = 0;
  static final Map<int, (Offset, int, int)> _apertos = {};

  /// Liga a trilha (uma vez por processo). Chamadas seguintes só trocam o destino.
  static void instalar(DestinoTrilha destino) {
    _destino = destino;
    if (_instalada) return;
    _instalada = true;
    if (!_contandoQuadros) {
      _contandoQuadros = true;
      SchedulerBinding.instance.addPersistentFrameCallback((_) => _quadros++);
    }
    GestureBinding.instance.pointerRouter.addGlobalRoute(_aoPonteiro);
    HardwareKeyboard.instance.addHandler(_aoTeclar);
    FocusManager.instance.addListener(agendar);
    agendar();
  }

  static bool _contandoQuadros = false;

  /// Desliga a trilha e esquece tudo (só para os testes: o programa a deixa ligada).
  @visibleForTesting
  static void desinstalar() {
    if (!_instalada) return;
    _instalada = false;
    GestureBinding.instance.pointerRouter.removeGlobalRoute(_aoPonteiro);
    HardwareKeyboard.instance.removeHandler(_aoTeclar);
    FocusManager.instance.removeListener(agendar);
    _retrato?.cancel();
    _retrato = null;
    _envio?.cancel();
    _envio = null;
    _pedidoDesde = null;
    _fila.clear();
    _vistos.clear();
    _estados.clear();
    _apertos.clear();
    _descartadas = 0;
    _destino = null;
    _tela = 'Acesso';
    _computador = '';
    _quadrosNaLeitura = -1;
    _gravando = false;
  }

  static bool get instalada => _instalada;

  static bool _gravando = false;

  /// A trilha só lê a tela e registra quando o nível do log é "Debug + trilha da tela".
  static bool get _ativa => _instalada && _gravando;

  /// Está gravando (nível do log com a trilha)?
  static bool get gravando => _gravando;

  /// Liga ou desliga a gravação, conforme o nível do log. Desligada, a trilha não lê a tela nem
  /// guarda nada: os ganchos continuam no lugar, mas voltam na primeira linha.
  static set gravando(bool v) {
    if (v == _gravando) return;
    _gravando = v;
    if (!_instalada) return;
    _retrato?.cancel();
    _retrato = null;
    _pedidoDesde = null;
    _vistos.clear();
    _estados.clear();
    _apertos.clear();
    _quadrosNaLeitura = -1;
    if (v) {
      // Começa do zero: cada parte da tela entra inteira na primeira leitura.
      _anotar('Navegação | trilha da tela ligada, na tela $_tela');
      agendar();
    }
  }

  /// A tela à vista ("Emitir", "Clientes"…). Trocar registra a navegação.
  static String get tela => _tela;
  static set tela(String nome) {
    if (nome == _tela) return;
    _tela = nome;
    _anotar('Navegação | abriu a tela $nome');
    agendar();
  }

  /// No modo cliente, o nome deste computador vai em cada linha (o log é o do servidor).
  static set computador(String nome) => _computador = nome.trim();

  /// Começo de uma sessão (entrou alguém): as telas são lidas de novo, por inteiro.
  static void novaSessao() {
    _vistos.clear();
    _estados.clear();
    agendar();
  }

  /// O que a pessoa fez num controle do programa, já em português (`clique em "Emitir"`).
  static void acao(BuildContext? contexto, String descricao) {
    if (!_ativa) return;
    _acoes++;
    // Dentro de uma área protegida, nem o rótulo do controle vai: ele pode ser o próprio
    // segredo (um código sugerido, por exemplo).
    final protegida = _protegido(contexto);
    _anotar(
      '${_ondeDoContexto(contexto)} | ${protegida ? 'ação em área protegida' : descricao}',
    );
    agendar();
  }

  static bool _protegido(BuildContext? c) {
    if (c == null || !c.mounted) return false;
    try {
      return c.findAncestorRenderObjectOfType<_RenderForaDaTrilha>() != null;
    } catch (_) {
      return false;
    }
  }

  /// Linha avulsa da trilha (uma situação que a tela quer deixar dita).
  static void anotar(String msg, {String nivel = 'info'}) {
    if (_ativa) _anotar(msg, nivel: nivel);
  }

  /// O texto que um controle mostra (para dizer no log em que a pessoa clicou).
  static String textoDe(BuildContext contexto, {int limite = 160}) {
    final partes = <String>[];
    var total = 0;
    void visitar(Element e) {
      if (total > limite) return;
      final w = e.widget;
      if (w is ForaDaTrilha) {
        // No nome de um controle, o resumo vai como está ("Registros").
        final r = w.resumo;
        if (r != null && r.isNotEmpty) partes.add(r);
        return;
      }
      if ((w is Offstage && w.offstage) || (w is Visibility && !w.visible)) return;
      if (_dicaDoMouse(w)) return;
      if (w is EditableText) {
        final v = w.obscureText ? '' : _doCampo(w.controller.text);
        if (v.isNotEmpty) {
          partes.add(v);
          total += v.length;
        }
        return;
      }
      if (w is RichText) {
        final t = _limpar(w.text.toPlainText(includeSemanticsLabels: false, includePlaceholders: false));
        if (t.isNotEmpty && (partes.isEmpty || partes.last != t)) {
          partes.add(t);
          total += t.length;
        }
      }
      e.visitChildElements(visitar);
    }

    try {
      if (contexto.mounted) (contexto as Element).visitChildElements(visitar);
    } catch (_) {
      return '';
    }
    return _cortar(partes.join(' '), limite);
  }

  /// Pede uma leitura da tela daqui a pouco (várias chamadas seguidas viram uma leitura só).
  static void agendar() {
    if (!_ativa) return;
    final agora = DateTime.now();
    final desde = _pedidoDesde ??= agora;
    // Pedidos sem parar (uma animação, uma lista que chega aos poucos) não adiam para sempre.
    if (_retrato != null && agora.difference(desde) >= _esperaMaxima) return;
    _retrato?.cancel();
    _retrato = Timer(_intervalo, _lerQuandoPronto);
  }

  /// Fechando o programa ou saindo: última leitura e envio do que estiver na fila.
  static Future<void> esvaziar() async {
    if (!_instalada) return;
    _retrato?.cancel();
    _retrato = null;
    _pedidoDesde = null;
    try {
      _ler();
    } catch (_) {}
    _envio?.cancel();
    _envio = null;
    for (var i = 0; i < 5 && _fila.isNotEmpty; i++) {
      if (_enviando) {
        await Future<void>.delayed(const Duration(milliseconds: 50));
        continue;
      }
      if (!await _enviar()) break;
    }
  }

  // ---- leitura da tela ------------------------------------------------------------------ //

  static void _lerQuandoPronto() {
    _retrato = null;
    _pedidoDesde = null;
    final agenda = SchedulerBinding.instance;
    // No meio de um quadro (ou com um já pedido), lê logo depois dele: o desenho está pronto.
    if (agenda.schedulerPhase != SchedulerPhase.idle || agenda.hasScheduledFrame) {
      agenda.addPostFrameCallback((_) => _ler());
      return;
    }
    _ler();
  }

  static void _ler() {
    if (!_ativa) return;
    // Nada foi desenhado desde a última leitura: a tela é a mesma.
    if (_quadros == _quadrosNaLeitura) return;
    _quadrosNaLeitura = _quadros;
    final cronometro = Stopwatch()..start();
    final lidos = _fotografar();
    for (final MapEntry(key: chave, value: lido) in lidos.entries) {
      final linhas = _linhas(lido.pedacos);
      if (lido.nome.isEmpty) {
        // O título é o primeiro texto da linha de título (o resto são botões dela).
        lido.nome = lido.titulo.isNotEmpty
            ? _cortar(lido.titulo.first, 80)
            : (linhas.isEmpty ? 'sem título' : _cortar(linhas.first, 80));
      }
      final onde = lido.janela ? 'Janela "${lido.nome}"' : lido.nome;
      final visto = _vistos[chave];
      // Cada estado inteiro de uma parte da tela fica lembrado (na sessão): voltar a uma aba
      // ou a uma tela já vista vira uma linha só, em vez do conteúdo de novo.
      final estados = _estados.putIfAbsent(chave, () => {});
      final assinatura = Object.hashAll(linhas);
      final jaVisto = estados[assinatura];
      if (visto == null) {
        if (lido.janela) _anotar('$onde | abriu');
        _anotarLinhas(onde, 'mostra', linhas);
      } else if (jaVisto != null &&
          linhas.length >= _minimoParaResumir &&
          !_mesmas(visto.linhas, linhas)) {
        _anotar('$onde | voltou a mostrar o mesmo que às $jaVisto (${linhas.length} linhas)');
      } else {
        final (sumiram, apareceram) = _diferenca(visto.linhas, linhas);
        if (sumiram.length > _maxSumidasListadas) {
          // O que sumiu já foi registrado quando apareceu.
          _anotar('$onde | sumiram ${sumiram.length} linhas');
        } else {
          _anotarLinhas(onde, 'sumiu', sumiram);
        }
        _anotarLinhas(onde, 'apareceu', apareceram);
      }
      if (jaVisto == null && linhas.isNotEmpty) {
        if (estados.length >= _maxEstadosPorParte) estados.remove(estados.keys.first);
        estados[assinatura] = _hora(DateTime.now());
      }
      _vistos[chave] = _Visto(lido.nome, lido.janela, linhas);
    }
    // Janela que não está mais na tela fechou. As telas que só saíram de vista guardam a
    // última leitura: na volta, entra só o que mudou.
    for (final chave in [..._vistos.keys]) {
      if (lidos.containsKey(chave)) continue;
      final v = _vistos[chave]!;
      if (v.janela) {
        _anotar('Janela "${v.nome}" | fechou');
        _vistos.remove(chave);
        _estados.remove(chave);
      }
    }
    final us = cronometro.elapsedMicroseconds;
    final ms = us ~/ 1000;
    if (ms > 60 && !_avisouLentidao) {
      _avisouLentidao = true;
      _anotar('Trilha | a leitura da tela levou $ms ms', nivel: 'warning');
    }
    // De tempos em tempos, quanto a leitura custa (para acompanhar a agilidade pelo log).
    _leituras++;
    _somaUs += us;
    if (us > _maximoUs) _maximoUs = us;
    if (_leituras >= _leiturasPorResumo) {
      final media = (_somaUs / _leituras / 1000).toStringAsFixed(1);
      final maximo = (_maximoUs / 1000).toStringAsFixed(1);
      _anotar('Trilha | $_leituras leituras da tela: média $media ms, máxima $maximo ms');
      _leituras = 0;
      _somaUs = 0;
      _maximoUs = 0;
    }
  }

  static const _leiturasPorResumo = 50;

  /// Estados já registrados de cada parte da tela: assinatura das linhas → hora (HH:MM:SS).
  static final Map<Object, Map<int, String>> _estados = {};
  static const _maxEstadosPorParte = 200;
  static const _minimoParaResumir = 4;
  static const _maxSumidasListadas = 8;

  static String _hora(DateTime t) {
    String d(int n) => n.toString().padLeft(2, '0');
    return '${d(t.hour)}:${d(t.minute)}:${d(t.second)}';
  }

  static bool _mesmas(List<String> a, List<String> b) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }
  static int _leituras = 0;
  static int _somaUs = 0;
  static int _maximoUs = 0;

  static Map<Object, _Lido> _fotografar() {
    final lidos = <Object, _Lido>{};
    final raiz = WidgetsBinding.instance.rootElement;
    if (raiz == null) return lidos;
    final tela = lidos['tela:$_tela'] = _Lido('Tela $_tela', false);
    var area = Rect.largest;
    for (final v in RendererBinding.instance.renderViews) {
      try {
        area = Offset.zero & v.size;
      } catch (_) {}
      break;
    }

    void visitar(Element e, _Lido parte, Rect corte, bool titulo) {
      final w = e.widget;
      if ((w is Offstage && w.offstage) || (w is Visibility && !w.visible)) return;
      if (_dicaDoMouse(w)) return;
      if (w is ForaDaTrilha) {
        final resumo = w.resumo;
        final r = _retangulo(e);
        if (resumo != null && resumo.isNotEmpty && r != null && r.overlaps(corte)) {
          parte.pedacos.add(_Pedaco('[$resumo]', r));
        }
        return;
      }
      if (w is SecaoNaTrilha) {
        parte = lidos.putIfAbsent(w.chave, () => _Lido(w.nome, w.janela));
        titulo = false;
      } else if (w is Dialog) {
        // Janela do Material (a de "Sair do Baiacu NFS-e?"): vale como janela também.
        parte = lidos.putIfAbsent(e, () => _Lido('', true));
        titulo = false;
      } else if (w is TituloNaTrilha) {
        titulo = true;
      }
      if (e is RenderObjectElement) {
        final ro = e.renderObject;
        if (ro is RenderOpacity && ro.opacity == 0) return;
        if (ro is RenderAnimatedOpacityMixin && ro.opacity.value == 0) return;
        if (ro is RenderAbstractViewport && ro is RenderBox) {
          final r = _retangulo(e);
          if (r != null) corte = corte.intersect(r);
          if (corte.isEmpty) return;
        }
      }
      if (w is RichText) {
        final t = _limpar(w.text.toPlainText(includeSemanticsLabels: false, includePlaceholders: false));
        if (t.isNotEmpty) {
          final r = _retangulo(e);
          if (r != null && r.overlaps(corte)) {
            parte.pedacos.add(_Pedaco(t, r));
            if (titulo) parte.titulo.add(t);
          }
        }
      } else if (w is EditableText) {
        final texto = w.controller.text;
        final v = texto.isEmpty ? '' : (w.obscureText ? '[oculto]' : _doCampo(texto));
        if (v.isNotEmpty) {
          final r = _retangulo(e);
          if (r != null && r.overlaps(corte)) parte.pedacos.add(_Pedaco(v, r));
        }
        return;
      }
      e.visitChildElements((f) => visitar(f, parte, corte, titulo));
    }

    visitar(raiz, tela, area, false);
    return lidos;
  }

  static Rect? _retangulo(Element e) {
    final ro = e.renderObject;
    if (ro is! RenderBox || !ro.attached || !ro.hasSize) return null;
    try {
      return MatrixUtils.transformRect(ro.getTransformTo(null), Offset.zero & ro.size);
    } catch (_) {
      return null;
    }
  }

  /// O balãozinho da dica do mouse: aparece só ao passar o mouse, não é conteúdo da tela.
  static bool _dicaDoMouse(Widget w) => w.runtimeType.toString() == '_TooltipOverlay';

  /// Junta os pedaços de texto em linhas, como aparecem: de cima para baixo e, na mesma
  /// altura, da esquerda para a direita.
  static List<String> _linhas(List<_Pedaco> pedacos) {
    if (pedacos.isEmpty) return const [];
    final ps = [...pedacos]
      ..sort((a, b) {
        final c = a.r.top.compareTo(b.r.top);
        return c != 0 ? c : a.r.left.compareTo(b.r.left);
      });
    final grupos = <List<_Pedaco>>[];
    var topo = 0.0;
    var base = 0.0;
    for (final p in ps) {
      final meio = p.r.center.dy;
      if (grupos.isNotEmpty && meio >= topo && meio <= base) {
        grupos.last.add(p);
      } else {
        grupos.add([p]);
        topo = p.r.top;
        base = p.r.bottom;
      }
    }
    final linhas = <String>[];
    for (final g in grupos) {
      g.sort((a, b) => a.r.left.compareTo(b.r.left));
      final b = StringBuffer();
      _Pedaco? anterior;
      for (final p in g) {
        if (anterior != null) {
          if (p.texto == anterior.texto) continue;
          b.write(p.r.left - anterior.r.right > 24 ? ' | ' : ' ');
        }
        b.write(p.texto);
        anterior = p;
      }
      final linha = _cortar(b.toString(), _maxTexto);
      if (linha.isNotEmpty) linhas.add(linha);
    }
    return linhas;
  }

  /// O que sumiu e o que apareceu, na ordem da tela (linhas repetidas contam uma a uma).
  static (List<String>, List<String>) _diferenca(List<String> antes, List<String> agora) {
    final sobra = <String, int>{};
    for (final l in antes) {
      sobra[l] = (sobra[l] ?? 0) + 1;
    }
    final apareceram = <String>[];
    for (final l in agora) {
      final n = sobra[l] ?? 0;
      if (n > 0) {
        sobra[l] = n - 1;
      } else {
        apareceram.add(l);
      }
    }
    final sumiram = <String>[];
    for (final l in antes) {
      final n = sobra[l] ?? 0;
      if (n > 0) {
        sumiram.add(l);
        sobra[l] = n - 1;
      }
    }
    return (sumiram, apareceram);
  }

  static void _anotarLinhas(String onde, String verbo, List<String> linhas) {
    final n = math.min(linhas.length, _maxLinhasPorParte);
    for (var i = 0; i < n; i++) {
      _anotar('$onde | $verbo: ${linhas[i]}');
    }
    if (linhas.length > n) {
      _anotar('$onde | $verbo: … e mais ${linhas.length - n} linha(s)');
    }
  }

  // ---- onde a pessoa está ----------------------------------------------------------------- //

  static String _onde(_RenderSecao? s) {
    if (s == null) return 'Tela $_tela';
    var nome = s.nome.isNotEmpty ? s.nome : (_vistos[s.chave]?.nome ?? '');
    if (nome.isEmpty) nome = 'sem título';
    return s.janela ? 'Janela "$nome"' : nome;
  }

  static String _ondeDoContexto(BuildContext? c) {
    if (c == null || !c.mounted) return 'Tela $_tela';
    try {
      final s =
          c.findAncestorRenderObjectOfType<_RenderSecao>() ?? _janelaAbaixo(c);
      if (s != null && s.nome.isEmpty && _vistos[s.chave] == null) {
        // Janela que acabou de abrir e ainda não foi lida: o nome vem do título.
        final nome = _tituloAcima(c);
        if (nome.isNotEmpty) return s.janela ? 'Janela "$nome"' : nome;
      }
      return _onde(s);
    } catch (_) {
      return 'Tela $_tela';
    }
  }

  /// O foco de uma janela fica no escopo em volta dela (a tecla Esc, por exemplo, chega por
  /// ali): a janela é a que está logo abaixo desse ponto.
  static _RenderSecao? _janelaAbaixo(BuildContext c) {
    _RenderSecao? achada;
    var vistos = 0;
    void visitar(Element e) {
      if (achada != null || ++vistos > 3000) return;
      final ro = e is RenderObjectElement ? e.renderObject : null;
      if (ro is _RenderSecao && ro.janela) {
        achada = ro;
        return;
      }
      e.visitChildElements(visitar);
    }

    (c as Element).visitChildElements(visitar);
    return achada;
  }

  static String _tituloAcima(BuildContext c) {
    Element? secao;
    c.visitAncestorElements((e) {
      if (e.widget is SecaoNaTrilha) {
        secao = e;
        return false;
      }
      return true;
    });
    final s = secao;
    if (s == null) return '';
    final partes = <String>[];
    void visitar(Element e, bool titulo) {
      if (partes.isNotEmpty) return;
      final w = e.widget;
      if (w is TituloNaTrilha) titulo = true;
      if (titulo && w is RichText) {
        final t = _limpar(w.text.toPlainText(includeSemanticsLabels: false, includePlaceholders: false));
        if (t.isNotEmpty) partes.add(t);
      }
      e.visitChildElements((f) => visitar(f, titulo));
    }

    s.visitChildElements((f) => visitar(f, false));
    return partes.isEmpty ? '' : _cortar(partes.first, 80);
  }

  // ---- ponteiro e teclado ----------------------------------------------------------------- //

  // A trilha nunca atrapalha o programa: uma falha dela vai para o log (poucas vezes) e para
  // por ali, sem chegar ao clique, à tecla ou ao desenho.
  static int _falhas = 0;

  static void _semFalhar(String onde, void Function() fazer) {
    try {
      fazer();
    } catch (e) {
      if (++_falhas <= 3) {
        _anotar('Trilha | falha interna em $onde: $e', nivel: 'warning');
      }
    }
  }

  static void _aoPonteiro(PointerEvent ev) {
    if (_gravando) _semFalhar('ponteiro', () => _tratarPonteiro(ev));
  }

  static void _tratarPonteiro(PointerEvent ev) {
    if (ev is PointerDownEvent) {
      // O contador de ações é guardado no aperto: o controle pode tratar o clique antes de
      // esta rota ver o soltar do botão.
      _apertos[ev.pointer] = (ev.position, ev.buttons, _acoes);
    } else if (ev is PointerUpEvent) {
      final aperto = _apertos.remove(ev.pointer);
      agendar();
      if (aperto == null) return;
      if ((ev.position - aperto.$1).distance > 18) return; // arrasto, não clique
      final direito = aperto.$2 & kSecondaryMouseButton != 0;
      final antes = aperto.$3;
      final posicao = ev.position;
      final vista = ev.viewId;
      // Depois de o controle tratar o clique: se ele já disse o que foi, basta. A espera cobre o
      // toque que aguarda um possível duplo clique (campos de texto, por exemplo).
      Timer(const Duration(milliseconds: 350), () {
        if (!_instalada || (_acoes != antes && !direito)) return;
        _semFalhar('clique', () => _cliqueSolto(posicao, vista, direito));
      });
    } else if (ev is PointerCancelEvent) {
      _apertos.remove(ev.pointer);
    } else if (ev is PointerScrollEvent) {
      agendar();
    }
  }

  static void _cliqueSolto(Offset posicao, int vista, bool direito) {
    final resultado = HitTestResult();
    try {
      WidgetsBinding.instance.hitTestInView(resultado, posicao, vista);
    } catch (_) {
      return;
    }
    String? texto;
    var protegido = false;
    var campo = false;
    _RenderSecao? secao;
    for (final entrada in resultado.path) {
      final alvo = entrada.target;
      if (alvo is _RenderForaDaTrilha) protegido = true;
      if (secao == null && alvo is _RenderSecao) secao = alvo;
      if (alvo is RenderEditable) campo = true;
      if (texto == null && alvo is RenderParagraph) {
        final t = _limpar(alvo.text.toPlainText(includeSemanticsLabels: false, includePlaceholders: false));
        if (t.isNotEmpty) texto = t;
      }
    }
    final que = direito ? 'clique com o botão direito' : 'clique';
    final em = protegido
        ? 'em área protegida'
        : campo
        ? 'em um campo de texto'
        : texto != null
        ? 'em "${_cortar(texto, 160)}"'
        : 'em área sem texto';
    _anotar('${_onde(secao)} | $que $em');
  }

  static final _teclasF = {
    LogicalKeyboardKey.f1, LogicalKeyboardKey.f2, LogicalKeyboardKey.f3, LogicalKeyboardKey.f4,
    LogicalKeyboardKey.f5, LogicalKeyboardKey.f6, LogicalKeyboardKey.f7, LogicalKeyboardKey.f8,
    LogicalKeyboardKey.f9, LogicalKeyboardKey.f10, LogicalKeyboardKey.f11, LogicalKeyboardKey.f12,
  };

  static final _modificadores = {
    LogicalKeyboardKey.controlLeft, LogicalKeyboardKey.controlRight,
    LogicalKeyboardKey.shiftLeft, LogicalKeyboardKey.shiftRight,
    LogicalKeyboardKey.altLeft, LogicalKeyboardKey.altRight,
    LogicalKeyboardKey.metaLeft, LogicalKeyboardKey.metaRight,
    LogicalKeyboardKey.altGraph, LogicalKeyboardKey.capsLock,
  };

  static bool _aoTeclar(KeyEvent e) {
    if (_gravando) _semFalhar('teclado', () => _tratarTecla(e));
    return false; // nunca consome a tecla
  }

  static void _tratarTecla(KeyEvent e) {
    if (e is! KeyDownEvent) return;
    final k = e.logicalKey;
    final foco = FocusManager.instance.primaryFocus?.context;
    var emCampo = false;
    try {
      emCampo = foco != null && foco.mounted && foco.findAncestorStateOfType<EditableTextState>() != null;
    } catch (_) {}
    final hw = HardwareKeyboard.instance;
    String? nome;
    if (k == LogicalKeyboardKey.enter || k == LogicalKeyboardKey.numpadEnter) {
      nome = 'Enter';
    } else if (k == LogicalKeyboardKey.escape) {
      nome = 'Esc';
    } else if (_teclasF.contains(k)) {
      nome = k.keyLabel;
    } else if (!emCampo && !_modificadores.contains(k)) {
      // Dentro de um campo, nenhuma combinação vai para o log: ela diria o que foi digitado.
      if (hw.isControlPressed || hw.isAltPressed || hw.isMetaPressed) {
        nome = [
          if (hw.isControlPressed) 'Ctrl',
          if (hw.isAltPressed) 'Alt',
          if (hw.isMetaPressed) 'Win',
          if (hw.isShiftPressed) 'Shift',
          k.keyLabel,
        ].join('+');
      } else if (k == LogicalKeyboardKey.delete) {
        nome = 'Delete';
      }
    }
    if (nome != null) {
      _anotar('${_ondeDoContexto(foco)} | tecla $nome');
    }
    if (nome != null || !emCampo || k == LogicalKeyboardKey.tab) agendar();
  }

  // ---- texto ---------------------------------------------------------------------------- //

  /// Sem ícones (fonte de ícones: área de uso privado), sem o marcador de controle embutido e
  /// com os espaços normalizados.
  static String _limpar(String t) {
    final b = StringBuffer();
    for (final r in t.runes) {
      if ((r >= 0xE000 && r <= 0xF8FF) || r >= 0xF0000 || r == 0xFFFC) continue;
      b.writeCharCode(r);
    }
    return b.toString().replaceAll(RegExp(r'\s+'), ' ').trim();
  }

  /// CPF ou CNPJ incompleto, com ou sem pontos, a partir de 8 dígitos (a raiz do CNPJ já diz de quem é). Os
  /// 9 dígitos de uma opção "código - descrição" (o NBS) e um valor ("11.222.333,44") não são.
  static final _documentoIncompleto = RegExp(
    r'(?<![0-9A-Za-z.,/-])(?:(?:\d{8,9}(?! - )|\d{10}|\d{12,13})(?![0-9A-Za-z])'
    r'|(?:\d{2}\.\d{3}\.\d{3}|\d{3}\.\d{3}\.\d{2,3})(?![0-9A-Za-z.,/-]))',
  );
  static final _digito = RegExp(r'\d');

  /// O que está escrito num campo. O núcleo mascara o CPF e o CNPJ completos; o que a pessoa ainda digita ou
  /// já apagou pela metade é mascarado aqui, onde se sabe que é um campo (num texto qualquer, 13 dígitos
  /// podem ser o número de uma nota).
  static String _doCampo(String t) => _limpar(t).replaceAllMapped(
    _documentoIncompleto,
    (m) => m[0]!.substring(0, 2) + m[0]!.substring(2).replaceAll(_digito, '*'),
  );

  static String _cortar(String t, int limite) =>
      t.length <= limite ? t : '${t.substring(0, limite)}…';

  // ---- envio ------------------------------------------------------------------------------ //

  static void _anotar(String msg, {String nivel = 'info'}) {
    if (!_ativa) return;
    final texto = _computador.isEmpty ? msg : '[$_computador] $msg';
    _fila.add({
      'nivel': nivel,
      'msg': texto,
      _em: '${DateTime.now().millisecondsSinceEpoch}',
    });
    _aparar();
    _envio ??= Timer(const Duration(milliseconds: 300), () {
      _envio = null;
      unawaited(_enviar());
    });
  }

  static void _aparar() {
    if (_fila.length <= _limiteFila) return;
    final excesso = _fila.length - _limiteFila;
    _fila.removeRange(0, excesso);
    _descartadas += excesso;
  }

  /// Manda o começo da fila. Devolve false quando o destino falhou (fica para depois).
  static Future<bool> _enviar() async {
    final destino = _destino;
    if (destino == null || _enviando || _fila.isEmpty) return _fila.isEmpty;
    _enviando = true;
    final originais = _fila.take(_porPedido).toList();
    _fila.removeRange(0, originais.length);
    final agora = DateTime.now();
    final lote = [for (final l in originais) _paraEnvio(l, agora)];
    final descartadas = _descartadas;
    if (descartadas > 0) {
      lote.insert(0, {
        'nivel': 'warning',
        'msg': 'Trilha da tela: $descartadas linha(s) não couberam na fila e ficaram fora do log.',
      });
    }
    var ok = true;
    try {
      await destino(lote);
      _descartadas -= descartadas;
    } catch (_) {
      // Sem destino agora (núcleo ainda não aberto, servidor fora): tenta de novo daqui a pouco.
      ok = false;
      _fila.insertAll(0, originais);
      _aparar();
    } finally {
      _enviando = false;
    }
    if (_fila.isNotEmpty) {
      _envio ??= Timer(Duration(milliseconds: ok ? 300 : 3000), () {
        _envio = null;
        unawaited(_enviar());
      });
    }
    return ok;
  }

  /// A linha como o destino a recebe (só nível e texto, como sempre). Atrasada: com a hora em
  /// que aconteceu no fim do texto.
  static Map<String, String> _paraEnvio(Map<String, String> l, DateTime agora) {
    var msg = l['msg'] ?? '';
    final em = int.tryParse(l[_em] ?? '');
    if (em != null) {
      final quando = DateTime.fromMillisecondsSinceEpoch(em);
      if (agora.difference(quando) >= atrasoAnotado) msg = comHoraDoAtraso(msg, quando);
    }
    return {'nivel': l['nivel'] ?? 'info', 'msg': msg};
  }
}
