/// Os controles do programa, montados como o cliente de referência os montava: mesmos
/// widgets do Material, mesmos parâmetros e mesmos padrões (espaço de 10 entre filhos de
/// linha e coluna, linha centrada na vertical, coluna alinhada à esquerda, dica do mouse com
/// 0,8 s de espera…). As telas descrevem o que querem; a aparência sai daqui.
library;

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../diagnostico.dart';
import '../editor_layout.dart';
import '../trilha.dart';

import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart' show SchedulerPhase;

import '../estilo.dart';
import 'menu_suspenso.dart';
import 'contorno_campo.dart';
import 'sangria.dart';

// Quem usa o kit enxerga os tamanhos (Letra, Medida).
export '../estilo.dart';
// E os ícones de papel fixo (calendário, lápis…): o mesmo objeto, o mesmo desenho.
export '../icones.dart';
export 'sangria.dart' show Sangria;
export '../editor_layout.dart' show ElementoLayoutGenerico, editorLayoutAtivo;
// E as marcas da trilha da tela (o que vai para o log).
export '../trilha.dart' show ForaDaTrilha, SecaoNaTrilha, TituloNaTrilha, Trilha;

// --------------------------------------------------------------------------- //
// Trava: uma região desabilitada desabilita tudo o que está dentro dela.
// --------------------------------------------------------------------------- //
class _Trava extends InheritedWidget {
  const _Trava({required this.travado, required super.child});
  final bool travado;

  @override
  bool updateShouldNotify(_Trava antigo) => antigo.travado != travado;
}

/// Desabilita os controles de [child] quando [se] é verdadeiro (ou quando já está dentro
/// de uma região travada).
class Travar extends StatelessWidget {
  const Travar({super.key, required this.se, required this.child});
  final bool se;
  final Widget child;

  @override
  Widget build(BuildContext context) =>
      _Trava(travado: se || travado(context), child: child);
}

bool travado(BuildContext context) =>
    context.dependOnInheritedWidgetOfExactType<_Trava>()?.travado ?? false;

/// A trava de uma região que nem sempre está à vista (uma tela guardada): escondida, ela
/// fica com a trava que tinha quando saiu de cena — abrir e fechar janelas não redesenha o
/// que ninguém está vendo; ao voltar, passa a valer a trava de agora.
class TravaDaVez extends StatefulWidget {
  const TravaDaVez({super.key, required this.aVista, required this.child});
  final bool aVista;
  final Widget child;

  @override
  State<TravaDaVez> createState() => _TravaDaVezState();
}

class _TravaDaVezState extends State<TravaDaVez> {
  bool _trava = false;

  @override
  Widget build(BuildContext context) {
    final agora = travado(context);
    if (widget.aVista) _trava = agora;
    return _Trava(travado: _trava, child: widget.child);
  }
}

// --------------------------------------------------------------------------- //
// Peças de moldura
// --------------------------------------------------------------------------- //
Widget comDica(String? mensagem, Widget filho) =>
    (mensagem == null || mensagem.isEmpty)
    ? filho
    : Tooltip(
        message: mensagem,
        waitDuration: const Duration(milliseconds: 800),
        child: filho,
      );

Widget comTamanho(Widget filho, {double? largura, double? altura}) =>
    (largura == null && altura == null)
    ? filho
    : SizedBox(width: largura, height: altura, child: filho);

/// Camada própria de pintura: animar o que está dentro não redesenha o que está fora.
Widget fronteira(Widget filho) => RepaintBoundary(child: filho);

/// Anel de progresso giratório em camada própria.
Widget anel({double tamanho = 20, double? traco, Color? cor}) => fronteira(
  SizedBox(
    width: tamanho,
    height: tamanho,
    child: CircularProgressIndicator(strokeWidth: traco, color: cor),
  ),
);

// --------------------------------------------------------------------------- //
// Texto
// --------------------------------------------------------------------------- //
class Tx extends StatelessWidget implements TextoLayout {
  const Tx(
    this.valor, {
    super.key,
    this.idLayout,
    this.tam,
    this.peso,
    this.cor,
    this.fundo,
    this.italico = false,
    this.alinhar = TextAlign.start,
    this.linhas,
    this.corte,
    this.semQuebra = false,
    this.fonte,
    this.largura,
    this.dica,
    this.selecionavel = false,
    this.altura,
    this.tema,
    this.trechos = const [],
  });

  final String valor;
  final double? tam;
  final FontWeight? peso;
  final Color? cor;
  final Color? fundo;
  final bool italico;
  final TextAlign alinhar;
  final int? linhas;
  final TextOverflow? corte;
  final bool semQuebra;
  final String? fonte;
  final double? largura;
  final String? dica;
  final bool selecionavel;
  final double? altura;
  final TextStyle? Function(TextTheme)? tema;
  final List<TextSpan> trechos;

  final String? idLayout;

  @override
  Widget build(BuildContext context) {
    final ajuste = ajusteLayout(context, idLayout);
    final p = ajuste.negrito == null
        ? peso
        : ajuste.negrito!
        ? FontWeight.bold
        : FontWeight.normal;
    final variacoes = <FontVariation>[
      if (p != null && p != FontWeight.bold && p != FontWeight.normal)
        FontVariation('wght', p.value.toDouble()),
    ];
    final estilo = ajuste.estilo(
      (tema?.call(Theme.of(context).textTheme) ?? const TextStyle()).copyWith(
        overflow: corte,
        fontSize: ajuste.tamanhoFonte ?? tam,
        fontWeight: p,
        fontStyle: italico ? FontStyle.italic : null,
        fontFamily: ajuste.fonte ?? fonte,
        fontVariations: variacoes,
        color:
            cor ??
            (trechos.isNotEmpty
                ? DefaultTextStyle.of(context).style.color
                : null),
        backgroundColor: fundo,
      ),
    );
    final exibido = ajuste.exibir(valor);
    final usarTrechos =
        trechos.isNotEmpty && !ajuste.substitui(valor) && !ajuste.oculto;
    Widget w;
    if (selecionavel) {
      w = usarTrechos
          ? SelectableText.rich(
              TextSpan(text: exibido, style: estilo, children: trechos),
              maxLines: linhas,
              textAlign: ajuste.alinhamento ?? alinhar,
              cursorWidth: 2.0,
              showCursor: false,
              enableInteractiveSelection: true,
              onTap: () {},
            )
          : SelectableText(
              exibido,
              maxLines: linhas,
              style: estilo,
              textAlign: ajuste.alinhamento ?? alinhar,
              cursorWidth: 2.0,
              showCursor: false,
              enableInteractiveSelection: true,
              onTap: () {},
            );
    } else {
      w = usarTrechos
          ? Text.rich(
              TextSpan(text: exibido, style: estilo, children: trechos),
              maxLines: linhas,
              softWrap: !semQuebra,
              textAlign: ajuste.alinhamento ?? alinhar,
            )
          : Text(
              exibido,
              maxLines: linhas,
              softWrap: !semQuebra,
              style: estilo,
              textAlign: ajuste.alinhamento ?? alinhar,
            );
    }
    return alvoLayout(
      context,
      comTamanho(
        comDica(dica, w),
        largura: ajuste.largura ?? largura,
        altura: ajuste.altura ?? altura,
      ),
      id: idLayout,
      nome: valor,
      propriedades: propriedadesTexto(
        context,
        exibido,
        estilo: estilo,
        alinhamento: ajuste.alinhamento ?? alinhar,
      ),
    );
  }
}

// --------------------------------------------------------------------------- //
// Linha e coluna
// --------------------------------------------------------------------------- //
WrapAlignment _quebraDe(MainAxisAlignment a) => switch (a) {
  MainAxisAlignment.start => WrapAlignment.start,
  MainAxisAlignment.end => WrapAlignment.end,
  MainAxisAlignment.center => WrapAlignment.center,
  MainAxisAlignment.spaceBetween => WrapAlignment.spaceBetween,
  MainAxisAlignment.spaceAround => WrapAlignment.spaceAround,
  MainAxisAlignment.spaceEvenly => WrapAlignment.spaceEvenly,
};

WrapCrossAlignment _cruzadoDe(CrossAxisAlignment a) => switch (a) {
  CrossAxisAlignment.start => WrapCrossAlignment.start,
  CrossAxisAlignment.end => WrapCrossAlignment.end,
  _ => WrapCrossAlignment.center,
};

/// Linha: espaço 10, centrada na vertical, ocupa toda a largura (a menos de [justa]).
Widget lin(
  List<Widget> filhos, {
  String? idLayout,
  double espaco = Medida.espacoEntreCampos,
  MainAxisAlignment principal = MainAxisAlignment.start,
  CrossAxisAlignment cruzado = CrossAxisAlignment.center,
  bool justa = false,
  bool quebra = false,
  double espacoLinhas = Medida.espacoEntreLinhas,
  double? largura,
  double? altura,
  bool rolar = false,
}) {
  return Builder(
    key: idLayout == null ? null : ValueKey(idLayout),
    builder: (context) {
      final ajuste = ajusteLayout(context, idLayout);
      Widget w = quebra
          ? Wrap(
              direction: Axis.horizontal,
              spacing: ajuste.espaco ?? espaco,
              runSpacing: ajuste.espacoLinhas ?? espacoLinhas,
              alignment: _quebraDe(principal),
              runAlignment: WrapAlignment.start,
              crossAxisAlignment: _cruzadoDe(cruzado),
              children: idLayout == null
                  ? itensVisiveisLayout(context, filhos)
                  : comEspacosLayout(
                      context,
                      filhos,
                      id: idLayout,
                      eixo: Axis.horizontal,
                      espaco: ajuste.espaco ?? espaco,
                      separadores: false,
                    ),
            )
          : Row(
              spacing: idLayout == null ? ajuste.espaco ?? espaco : 0,
              mainAxisSize: justa ? MainAxisSize.min : MainAxisSize.max,
              mainAxisAlignment: principal,
              crossAxisAlignment: cruzado,
              children: idLayout == null
                  ? itensVisiveisLayout(context, filhos)
                  : comEspacosLayout(
                      context,
                      filhos,
                      id: idLayout,
                      eixo: Axis.horizontal,
                      espaco: ajuste.espaco ?? espaco,
                    ),
            );
      if (rolar) {
        w = Rolagem(
          direcao: quebra ? Axis.vertical : Axis.horizontal,
          child: w,
        );
      }
      final sized = comTamanho(
        w,
        largura: ajuste.largura ?? largura,
        altura: ajuste.altura ?? altura,
      );
      if (idLayout == null) return sized;
      return GrupoLayoutScope(
        id: idLayout,
        child: alvoLayout(
          context,
          sized,
          id: idLayout,
          nome: 'Linha',
          tipo: 'grupo',
          grupo: true,
          propriedades: {
            'espaco': ajuste.espaco ?? espaco,
            'espacoLinhas': ajuste.espacoLinhas ?? espacoLinhas,
          },
        ),
      );
    },
  );
}

/// Coluna: espaço 10, alinhada à esquerda, ocupa toda a altura (a menos de [justa]).
Widget col(
  List<Widget> filhos, {
  String? idLayout,
  double espaco = Medida.espacoEntreLinhas,
  MainAxisAlignment principal = MainAxisAlignment.start,
  CrossAxisAlignment cruzado = CrossAxisAlignment.start,
  bool justa = false,
  double? largura,
  double? altura,
  bool rolar = false,
  ScrollController? controle,
  double sangria = 0,
}) {
  return Builder(
    key: idLayout == null ? null : ValueKey(idLayout),
    builder: (context) {
      final ajuste = ajusteLayout(context, idLayout);
      Widget w = Column(
        mainAxisAlignment: principal,
        spacing: idLayout == null ? ajuste.espaco ?? espaco : 0,
        mainAxisSize: justa ? MainAxisSize.min : MainAxisSize.max,
        crossAxisAlignment: cruzado,
        children: idLayout == null
            ? itensVisiveisLayout(context, filhos)
            : comEspacosLayout(
                context,
                filhos,
                id: idLayout,
                eixo: Axis.vertical,
                espaco: ajuste.espaco ?? espaco,
              ),
      );
      if (rolar) {
        w = Rolagem(direcao: Axis.vertical, controle: controle, sangria: sangria, child: w);
      }
      final sized = comTamanho(
        w,
        largura: ajuste.largura ?? largura,
        altura: ajuste.altura ?? altura,
      );
      if (idLayout == null) return sized;
      return GrupoLayoutScope(
        id: idLayout,
        child: alvoLayout(
          context,
          sized,
          id: idLayout,
          nome: 'Coluna',
          tipo: 'grupo',
          grupo: true,
          propriedades: {'espaco': ajuste.espaco ?? espaco},
        ),
      );
    },
  );
}

/// Rolagem com barra, em que o conteúdo ocupa pelo menos a área visível (o alinhamento do
/// que está dentro continua valendo quando sobra espaço). A barra fica à vista sempre que há
/// o que rolar: é ela que avisa que a tela não coube inteira.
class Rolagem extends StatefulWidget {
  const Rolagem({
    super.key,
    required this.child,
    this.direcao = Axis.vertical,
    this.justa = false,
    this.controle,
    this.folgaDaBarra = false,
    this.sangria = 0,
  });
  final Widget child;
  final Axis direcao;

  /// Quanto um painel de dentro ([Sangria]) pode passar das laterais sem ser cortado.
  final double sangria;

  /// Enquanto houver o que rolar, o conteúdo recua a largura da barra, para ela não ficar por
  /// cima de um botão encostado na borda. Sem rolagem, o conteúdo usa a largura toda e segue
  /// alinhado com o que está fora da área rolável.
  final bool folgaDaBarra;

  /// Largura reservada para a barra quando [folgaDaBarra] está ligado.
  static const larguraDaBarra = 14.0;

  /// O conteúdo fica do tamanho que tem (não estica até a área visível).
  final bool justa;
  final ScrollController? controle;

  @override
  State<Rolagem> createState() => _RolagemState();
}

class _RolagemState extends State<Rolagem> {
  ScrollController? _proprio;
  final _medidas = _Medidas();
  var _rola = false;

  bool _mediu(ScrollMetricsNotification n) {
    // Só a rolagem desta área: os campos de texto de dentro têm rolagem própria e avisam também.
    if (n.depth != 0 || n.metrics.axis != widget.direcao) return false;
    final rola = n.metrics.maxScrollExtent > 0;
    if (rola != _rola) {
      void aplicar() {
        if (mounted && _rola != rola) setState(() => _rola = rola);
      }

      // O aviso costuma chegar depois do quadro; se vier no meio do layout, espera o fim dele.
      final fase = WidgetsBinding.instance.schedulerPhase;
      if (fase == SchedulerPhase.persistentCallbacks || fase == SchedulerPhase.midFrameMicrotasks) {
        WidgetsBinding.instance.addPostFrameCallback((_) => aplicar());
        WidgetsBinding.instance.scheduleFrame();
      } else {
        aplicar();
      }
    }
    return false;
  }

  ScrollController get _c =>
      widget.controle ?? (_proprio ??= ScrollController());

  @override
  void dispose() {
    _proprio?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    var conteudo = widget.child;
    if (widget.folgaDaBarra) {
      // O Padding fica sempre na árvore (só o valor muda): trocar a estrutura recriaria o
      // conteúdo e tiraria o foco do campo em que a pessoa está digitando.
      final folga = _rola ? Rolagem.larguraDaBarra : 0.0;
      conteudo = Padding(
        padding: widget.direcao == Axis.vertical
            ? EdgeInsets.only(right: folga)
            : EdgeInsets.only(bottom: folga),
        child: conteudo,
      );
    }
    Widget area = SingleChildScrollView(
      controller: _c,
      scrollDirection: widget.direcao,
      clipBehavior: widget.sangria > 0 ? Clip.none : Clip.hardEdge,
      child: widget.justa
          ? conteudo
          : _MinimoDeDentro(
              medidas: _medidas,
              direcao: widget.direcao,
              child: conteudo,
            ),
    );
    if (widget.sangria > 0) area = ClipRect(clipper: CorteComSangria(widget.sangria), child: area);
    Widget rolavel = Scrollbar(
      thumbVisibility: true,
      controller: _c,
      child: ScrollConfiguration(
        behavior: ScrollConfiguration.of(context).copyWith(scrollbars: false),
        child: area,
      ),
    );
    if (widget.folgaDaBarra) {
      rolavel = NotificationListener<ScrollMetricsNotification>(
        onNotification: _mediu,
        child: rolavel,
      );
    }
    return widget.justa
        ? rolavel
        : _LeitorDeFora(medidas: _medidas, child: rolavel);
  }
}

class _Medidas {
  BoxConstraints? valor;
  RenderObject? ouvinte;
}

class _LeitorDeFora extends SingleChildRenderObjectWidget {
  const _LeitorDeFora({required this.medidas, super.child});
  final _Medidas medidas;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderLeitorDeFora(medidas);

  @override
  void updateRenderObject(BuildContext context, _RenderLeitorDeFora r) {
    r.medidas = medidas;
  }
}

class _RenderLeitorDeFora extends RenderProxyBox {
  _RenderLeitorDeFora(this.medidas);
  _Medidas medidas;

  @override
  void performLayout() {
    final mudou = medidas.valor != constraints;
    medidas.valor = constraints;
    if (mudou && medidas.ouvinte != null) {
      invokeLayoutCallback<BoxConstraints>((_) {
        medidas.ouvinte?.markNeedsLayout();
      });
    }
    super.performLayout();
  }
}

class _MinimoDeDentro extends SingleChildRenderObjectWidget {
  const _MinimoDeDentro({
    required this.medidas,
    required this.direcao,
    super.child,
  });
  final _Medidas medidas;
  final Axis direcao;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderMinimoDeDentro(medidas, direcao);

  @override
  void updateRenderObject(BuildContext context, _RenderMinimoDeDentro r) {
    r
      ..medidas = medidas
      ..direcao = direcao;
  }
}

class _RenderMinimoDeDentro extends RenderProxyBox {
  _RenderMinimoDeDentro(this.medidas, this.direcao);
  _Medidas medidas;
  Axis direcao;

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    medidas.ouvinte = this;
  }

  @override
  void detach() {
    if (medidas.ouvinte == this) medidas.ouvinte = null;
    super.detach();
  }

  @override
  void performLayout() {
    if (child == null) {
      size = computeSizeForNoChild(constraints);
      return;
    }
    var limites = constraints;
    final fora = medidas.valor;
    if (fora != null) {
      if (direcao == Axis.vertical && fora.hasBoundedHeight) {
        limites = limites.copyWith(minHeight: fora.maxHeight);
      } else if (direcao == Axis.horizontal && fora.hasBoundedWidth) {
        limites = limites.copyWith(minWidth: fora.maxWidth);
      }
    }
    child!.layout(limites, parentUsesSize: true);
    size = child!.size;
  }
}

// --------------------------------------------------------------------------- //
// Caixa
// --------------------------------------------------------------------------- //
class Ct extends StatelessWidget {
  const Ct({
    super.key,
    this.child,
    this.largura,
    this.altura,
    this.padding,
    this.margem,
    this.alinhar,
    this.cor,
    this.raio,
    this.borda,
    this.sombra,
    this.forma,
    this.gradiente,
    this.imagem,
    this.recorte,
    this.aoClicar,
    this.aoPairar,
    this.dica,
    this.animar,
    this.curva = Curves.linear,
    this.desabilitado = false,
    this.opacidade,
    this.idLayout,
  });

  final Widget? child;
  final double? largura;
  final double? altura;
  final EdgeInsetsGeometry? padding;
  final EdgeInsetsGeometry? margem;
  final AlignmentGeometry? alinhar;
  final Color? cor;
  final BorderRadius? raio;
  final BoxBorder? borda;
  final List<BoxShadow>? sombra;
  final BoxShape? forma;
  final Gradient? gradiente;
  final DecorationImage? imagem;
  final Clip? recorte;
  final VoidCallback? aoClicar;
  final ValueChanged<bool>? aoPairar;
  final String? dica;
  final Duration? animar;
  final Curve curva;
  final bool desabilitado;
  final double? opacidade;

  /// Com [idLayout], o editor de layout ajusta a cor de fundo, a largura e a altura (faixas,
  /// cartões, selos). O que está dentro continua ajustável por conta própria.
  final String? idLayout;

  @override
  Widget build(BuildContext context) {
    final ajuste = ajusteLayout(context, idLayout);
    final cor = ajuste.fundo ?? this.cor;
    final largura = ajuste.largura ?? this.largura;
    final altura = ajuste.altura ?? this.altura;
    final decorado =
        cor != null ||
        borda != null ||
        raio != null ||
        gradiente != null ||
        forma != null ||
        sombra != null ||
        imagem != null;
    final decoracao = decorado
        ? BoxDecoration(
            color: cor,
            border: borda == null ? null : BordaFina(borda!),
            borderRadius: forma == BoxShape.circle ? null : raio,
            gradient: gradiente,
            shape: forma ?? BoxShape.rectangle,
            boxShadow: sombra,
            image: imagem,
          )
        : null;
    final clip = recorte ?? (raio != null ? Clip.antiAlias : Clip.none);
    Widget w = animar == null
        ? Container(
            width: largura,
            height: altura,
            margin: margem,
            padding: padding,
            alignment: alinhar,
            decoration: decoracao,
            clipBehavior: clip,
            child: child,
          )
        : AnimatedContainer(
            duration: animar!,
            curve: curva,
            width: largura,
            height: altura,
            margin: margem,
            padding: padding,
            alignment: alinhar,
            decoration: decoracao,
            clipBehavior: clip,
            child: child,
          );
    final inerte = desabilitado || travado(context);
    if ((aoClicar != null || aoPairar != null) && !inerte) {
      w = MouseRegion(
        cursor: inerte
            ? SystemMouseCursors.basic
            : aoClicar != null
            ? SystemMouseCursors.click
            : MouseCursor.defer,
        onEnter: aoPairar != null ? (_) => aoPairar!(true) : null,
        onExit: aoPairar != null ? (_) => aoPairar!(false) : null,
        child: GestureDetector(
          // A área toda é clicável, inclusive os vãos entre os textos (sem fundo, o padrão só
          // pegava o clique em cima do que está desenhado).
          behavior: aoClicar == null ? null : HitTestBehavior.opaque,
          onTap: aoClicar == null ? null : () => Diagnostico.acionar(
            context.getInheritedWidgetOfExactType<ItemLayoutScope>()?.chave, aoClicar),
          child: w,
        ),
      );
    }
    if (opacidade != null) w = Opacity(opacity: opacidade!, child: w);
    final pronto = comTamanho(comDica(dica, w), largura: largura, altura: altura);
    if (idLayout == null) return pronto;
    return GrupoLayoutScope(
      id: idLayout!,
      child: alvoLayout(
        context,
        pronto,
        id: idLayout,
        nome: 'Caixa',
        tipo: 'caixa',
        grupo: true,
        propriedades: {
          'fundo': (cor ?? Colors.transparent).toARGB32(),
        },
      ),
    );
  }
}

/// Área sensível ao mouse (cursor, toque, entrada/saída, arrasto) em volta de um conteúdo.
class Gesto extends StatelessWidget {
  const Gesto({
    super.key,
    required this.child,
    this.cursor,
    this.aoTocar,
    this.aoTocarEm,
    this.aoEntrar,
    this.aoSair,
    this.aoArrastarInicio,
    this.aoArrastar,
    this.aoArrastarFim,
    this.aoDuploToque,
    this.trilha,
  });
  final Widget child;
  final MouseCursor? cursor;
  final VoidCallback? aoTocar;

  /// Como o toque vai para o log: nulo = o texto que o conteúdo mostra; vazio = não registra
  /// (o véu de uma janela, por exemplo: o clique solto já diz onde foi).
  final String? trilha;
  final void Function(TapDownDetails)? aoTocarEm;
  final VoidCallback? aoEntrar;
  final VoidCallback? aoSair;
  final void Function(DragStartDetails)? aoArrastarInicio;
  final void Function(DragUpdateDetails)? aoArrastar;
  final void Function(DragEndDetails)? aoArrastarFim;
  final VoidCallback? aoDuploToque;

  @override
  Widget build(BuildContext context) {
    final inerte = travado(context);
    Widget w = child;
    final temGesto =
        aoTocar != null ||
        aoTocarEm != null ||
        aoArrastarInicio != null ||
        aoArrastar != null ||
        aoArrastarFim != null ||
        aoDuploToque != null;
    void anotar(String como) {
      if (trilha == '') return;
      final texto = trilha ?? Trilha.textoDe(context);
      Trilha.acao(
        context,
        texto.isEmpty ? '$como em um controle sem texto' : '$como em "$texto"',
      );
    }

    if (temGesto) {
      w = GestureDetector(
        behavior: HitTestBehavior.translucent,
        onTap: inerte || aoTocar == null
            ? null
            : () {
                anotar('clique');
                Diagnostico.acionar(
                  context.getInheritedWidgetOfExactType<ItemLayoutScope>()?.chave,
                  aoTocar,
                );
              },
        onTapDown: inerte ? null : aoTocarEm,
        onDoubleTap: inerte || aoDuploToque == null
            ? null
            : () {
                anotar('clique duplo');
                aoDuploToque!();
              },
        onPanStart: inerte ? null : aoArrastarInicio,
        onPanUpdate: inerte ? null : aoArrastar,
        onPanEnd: inerte ? null : aoArrastarFim,
        child: w,
      );
    }
    if (cursor != null || aoEntrar != null || aoSair != null) {
      w = MouseRegion(
        // Numa região travada (desabilitada), nada de mãozinha nem realce de hover.
        cursor: cursor == null
            ? MouseCursor.defer
            : inerte
            ? SystemMouseCursors.basic
            : cursor!,
        onEnter: aoEntrar != null && !inerte ? (_) => aoEntrar!() : null,
        onExit: aoSair != null ? (_) => aoSair!() : null,
        child: w,
      );
    }
    return w;
  }
}

/// Deixa o ponteiro atravessar: quem está por baixo recebe os cliques e o hover.
class PonteiroTransparente extends SingleChildRenderObjectWidget {
  const PonteiroTransparente({super.key, super.child});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderPonteiroTransparente();
}

class _RenderPonteiroTransparente extends RenderProxyBox {
  @override
  bool hitTest(BoxHitTestResult result, {required Offset position}) {
    super.hitTest(result, position: position);
    return false;
  }
}

// --------------------------------------------------------------------------- //
// Botões
// --------------------------------------------------------------------------- //
/// Estilo próprio de um botão: só o que é dito muda (cor do texto, do fundo, cursor por
/// estado); o resto continua vindo do tema. A elevação passa a 1 em todos os estados — é o
/// que distingue, no desenho, um botão "com estilo" dos que só seguem o tema.
ButtonStyle estiloProprio({
  Color? cor,
  Color? fundo,
  Color? borda,
  WidgetStateProperty<MouseCursor?>? cursor,
}) => ButtonStyle(
  side: borda == null ? null : WidgetStatePropertyAll(BorderSide(color: borda)),
  foregroundColor: cor == null ? null : WidgetStatePropertyAll(cor),
  backgroundColor: fundo == null ? null : WidgetStatePropertyAll(fundo),
  elevation: const WidgetStatePropertyAll(1.0),
  mouseCursor: cursor,
);

/// Cursor comum: mãozinha quando ativo, seta quando desabilitado.
final WidgetStateProperty<MouseCursor?> cursorTrava =
    WidgetStateProperty.resolveWith(
      (estados) => estados.contains(WidgetState.disabled)
          ? SystemMouseCursors.basic
          : SystemMouseCursors.click,
    );

enum TipoBotao { cheio, contorno, texto }

class Botao extends StatelessWidget {
  const Botao(
    this.rotulo, {
    super.key,
    this.idLayout,
    this.tipo = TipoBotao.cheio,
    this.icone,
    this.corIcone,
    this.filho,
    this.aoClicar,
    this.desabilitado = false,
    this.dica,
    this.largura,
    this.altura,
    this.cor,
    this.fundo,
    this.cursorTravado = false,
    this.foco,
    this.focoInicial = false,
    this.compacto = false,
  }) : borda = null;

  const Botao.contorno(
    this.rotulo, {
    super.key,
    this.idLayout,
    this.icone,
    this.corIcone,
    this.filho,
    this.aoClicar,
    this.desabilitado = false,
    this.dica,
    this.largura,
    this.altura,
    this.cor,
    this.fundo,
    this.borda,
    this.cursorTravado = false,
    this.foco,
    this.focoInicial = false,
    this.compacto = false,
  }) : tipo = TipoBotao.contorno;

  const Botao.texto(
    this.rotulo, {
    super.key,
    this.idLayout,
    this.icone,
    this.corIcone,
    this.filho,
    this.aoClicar,
    this.desabilitado = false,
    this.dica,
    this.largura,
    this.altura,
    this.cor,
    this.fundo,
    this.cursorTravado = false,
    this.foco,
    this.focoInicial = false,
    this.compacto = false,
  }) : tipo = TipoBotao.texto,
       borda = null;

  final String? rotulo;
  final TipoBotao tipo;
  final IconData? icone;
  final Color? corIcone;

  /// Conteúdo no lugar do rótulo.
  final Widget? filho;
  final VoidCallback? aoClicar;
  final bool desabilitado;
  final String? dica;
  final double? largura;
  final double? altura;

  /// Cor do texto, do fundo e da borda (só no de contorno): como um estilo próprio só com essas cores.
  final Color? cor;
  final Color? fundo;
  final Color? borda;

  /// Desabilitado mostra a seta normal em vez da mãozinha.
  final bool cursorTravado;
  final FocusNode? foco;
  final bool focoInicial;

  /// Sem folga nem tamanho mínimo (botão de texto dentro de uma célula de tabela).
  final bool compacto;

  final String? idLayout;

  /// Como o botão aparece no log: o rótulo, o texto do conteúdo ou a dica.
  String _rotuloNaTrilha(BuildContext context) {
    final r = rotulo?.trim() ?? '';
    if (r.isNotEmpty) return r;
    final t = Trilha.textoDe(context);
    if (t.isNotEmpty) return t;
    return dica ?? idLayout ?? 'botão sem texto';
  }

  @override
  Widget build(BuildContext context) {
    final ajuste = ajusteLayout(context, idLayout);
    final ativo = !desabilitado && !travado(context);
    final aperta = ativo
        ? () {
            Trilha.acao(context, 'clique em "${_rotuloNaTrilha(context)}"');
            // A dica some no clique: a janela que o botão abre cobre o botão, e o mouse, parado
            // embaixo dela, nunca "sai" dele (a dica ficava presa na tela).
            Tooltip.dismissAllToolTips();
            Diagnostico.acionar(idLayout, aoClicar);
          }
        : null;
    final longo = ativo ? () {} : null;
    final void Function(bool)? paira = ativo ? (_) {} : null;
    final fundo = ajuste.fundo ?? this.fundo;
    final base = cor != null || fundo != null || borda != null
        ? estiloProprio(cor: cor, fundo: fundo, borda: borda, cursor: cursorTrava)
        : ButtonStyle(mouseCursor: cursorTrava);
    final estiloTema = switch (tipo) {
      TipoBotao.cheio => FilledButtonTheme.of(context).style,
      TipoBotao.contorno => OutlinedButtonTheme.of(context).style,
      TipoBotao.texto => TextButtonTheme.of(context).style,
    };
    final st = ajuste.temFonte || ajuste.alinhamento != null
        ? base.copyWith(
            alignment: ajuste.alinhamentoBotao,
            foregroundColor: ajuste.cor == null
                ? null
                : WidgetStatePropertyAll(ajuste.cor),
            textStyle: WidgetStatePropertyAll(
              ajuste.estilo(
                estiloTema?.textStyle?.resolve({}) ??
                    Theme.of(context).textTheme.labelLarge ??
                    const TextStyle(),
              ),
            ),
          )
        : base;
    // Compacto: sem folga nem tamanho mínimo, para caber numa célula de tabela.
    final estilo = compacto
        ? st.copyWith(
            padding: const WidgetStatePropertyAll(EdgeInsets.symmetric(horizontal: 4)),
            minimumSize: const WidgetStatePropertyAll(Size.zero),
            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          )
        : st;
    final textoOriginal =
        rotulo ??
        (filho is Text
            ? (filho as Text).data ?? ''
            : filho is Tx
            ? (filho as Tx).valor
            : '');
    final conteudo = ajuste.substitui(textoOriginal) || ajuste.oculto
        ? Text(
            ajuste.exibir(textoOriginal),
            textAlign: ajuste.alinhamento ?? TextAlign.center,
          )
        : filho ??
              (rotulo == null
                  ? null
                  : Text(
                      ajuste.exibir(rotulo!),
                      textAlign: ajuste.alinhamento ?? TextAlign.center,
                    ));
    final ic = icone == null
        ? null
        : Icon(icone, color: ajuste.corIcone ?? corIcone);
    Widget b;
    switch (tipo) {
      case TipoBotao.cheio:
        b = ic != null
            ? FilledButton.icon(
                style: estilo,
                autofocus: focoInicial,
                focusNode: foco,
                onPressed: aperta,
                onLongPress: longo,
                onHover: paira,
                clipBehavior: Clip.none,
                icon: ic,
                label: conteudo ?? const SizedBox.shrink(),
              )
            : FilledButton(
                style: estilo,
                autofocus: focoInicial,
                focusNode: foco,
                onPressed: aperta,
                onLongPress: longo,
                onHover: paira,
                clipBehavior: Clip.none,
                child: conteudo,
              );
      case TipoBotao.contorno:
        b = ic != null
            ? OutlinedButton.icon(
                autofocus: focoInicial,
                focusNode: foco,
                onPressed: aperta,
                onLongPress: longo,
                clipBehavior: Clip.none,
                style: estilo,
                icon: ic,
                label: conteudo ?? const SizedBox.shrink(),
              )
            : OutlinedButton(
                autofocus: focoInicial,
                focusNode: foco,
                onPressed: aperta,
                onLongPress: longo,
                clipBehavior: Clip.none,
                onHover: paira,
                style: estilo,
                child: conteudo,
              );
      case TipoBotao.texto:
        b = ic != null
            ? TextButton.icon(
                autofocus: focoInicial,
                focusNode: foco,
                onPressed: aperta,
                onLongPress: longo,
                onHover: paira,
                style: estilo,
                clipBehavior: Clip.none,
                icon: ic,
                label: conteudo ?? const SizedBox.shrink(),
              )
            : TextButton(
                autofocus: focoInicial,
                focusNode: foco,
                style: estilo,
                onPressed: aperta,
                onLongPress: longo,
                onHover: paira,
                clipBehavior: Clip.none,
                child: conteudo ?? const Text(''),
              );
    }
    return alvoLayout(
      context,
      comTamanho(
        comDica(dica, b),
        largura: ajuste.largura ?? largura,
        altura: ajuste.altura ?? altura,
      ),
      id: idLayout,
      nome: rotulo ?? dica ?? 'Botão',
      tipo: 'botao',
      propriedades: {
        ...propriedadesTexto(
          context,
          ajuste.exibir(textoOriginal),
          alinhamento: ajuste.alinhamento ?? TextAlign.center,
          cor:
              st.foregroundColor?.resolve({}) ??
              estiloTema?.foregroundColor?.resolve({}) ??
              (tipo == TipoBotao.cheio
                  ? Theme.of(context).colorScheme.onPrimary
                  : Theme.of(context).colorScheme.primary),
          estilo:
              st.textStyle?.resolve({}) ?? estiloTema?.textStyle?.resolve({}),
        ),
        'fundo':
            (fundo ??
                    estiloTema?.backgroundColor?.resolve({}) ??
                    (tipo == TipoBotao.cheio
                        ? Theme.of(context).colorScheme.primary
                        : Colors.transparent))
                .toARGB32(),
        if (icone != null)
          'corIcone':
              (ajuste.corIcone ??
                      corIcone ??
                      st.foregroundColor?.resolve({}) ??
                      (tipo == TipoBotao.cheio
                          ? Theme.of(context).colorScheme.onPrimary
                          : Theme.of(context).colorScheme.primary))
                  .toARGB32(),
      },
    );
  }
}

/// Quanto tempo o "certinho" fica no lugar do ícone de copiar.
const tempoCopiado = Duration(seconds: 5);

/// Marca de "copiado" de um botão de copiar: fica ligada por [tempoCopiado] e volta sozinha ao
/// ícone de copiar. Cada cópia nova recomeça a contagem.
class MarcaCopiado extends ValueNotifier<bool> {
  MarcaCopiado() : super(false);
  Timer? _volta;

  void marcar() {
    _volta?.cancel();
    value = true;
    _volta = Timer(tempoCopiado, () => value = false);
  }

  void limpar() {
    _volta?.cancel();
    value = false;
  }

  @override
  void dispose() {
    _volta?.cancel();
    super.dispose();
  }
}

class BotaoIcone extends StatelessWidget {
  const BotaoIcone(
    this.icone, {
    super.key,
    this.idLayout,
    this.aoClicar,
    this.dica,
    this.cor,
    this.tamanho,
    this.desabilitado = false,
    this.padding,
    this.largura,
    this.altura,
    this.filho,
    this.estilo,
    this.restricoes,
    this.cursorTravado = false,
  });
  final IconData? icone;
  final VoidCallback? aoClicar;
  final String? dica;
  final Color? cor;
  final double? tamanho;
  final bool desabilitado;
  final EdgeInsetsGeometry? padding;
  final double? largura;
  final double? altura;
  final Widget? filho;
  final ButtonStyle? estilo;
  final BoxConstraints? restricoes;
  final bool cursorTravado;

  final String? idLayout;

  @override
  Widget build(BuildContext context) {
    final ajuste = ajusteLayout(context, idLayout);
    final ativo = !desabilitado && !travado(context);
    final b = IconButton(
      autofocus: false,
      enableFeedback: true,
      padding: padding,
      icon: filho ?? Icon(icone, color: ajuste.cor ?? cor),
      iconSize: ajuste.tamanhoFonte ?? tamanho,
      style: (estilo ?? const ButtonStyle()).copyWith(mouseCursor: cursorTrava),
      constraints: restricoes,
      onLongPress: ativo ? () {} : null,
      onHover: ativo ? (_) {} : null,
      onPressed: ativo
          ? () {
              Trilha.acao(
                context,
                'clique em "${dica ?? idLayout ?? 'botão de ícone sem dica'}"',
              );
              // A dica some no clique (ver Botao).
              Tooltip.dismissAllToolTips();
              Diagnostico.acionar(idLayout, aoClicar);
            }
          : null,
    );
    return alvoLayout(
      context,
      comTamanho(
        comDica(dica, b),
        largura: ajuste.largura ?? largura,
        altura: ajuste.altura ?? altura,
      ),
      id: idLayout,
      nome: dica ?? 'Botão de ícone',
      tipo: 'icone',
      propriedades: {
        'tamanhoFonte': ajuste.tamanhoFonte ?? tamanho ?? 24,
        'cor':
            (ajuste.cor ??
                    cor ??
                    IconTheme.of(context).color ??
                    Theme.of(context).colorScheme.onSurfaceVariant)
                .toARGB32(),
      },
    );
  }
}

/// Ícone solto (de faixa, de aviso, de cabeçalho): o editor de layout ajusta a cor e o tamanho.
class Ico extends StatelessWidget {
  const Ico(
    this.icone, {
    super.key,
    required this.idLayout,
    this.cor,
    this.tamanho,
    this.dica,
  });

  final IconData icone;
  final String idLayout;
  final Color? cor;
  final double? tamanho;
  final String? dica;

  @override
  Widget build(BuildContext context) {
    final ajuste = ajusteLayout(context, idLayout);
    final tema = IconTheme.of(context);
    final cor = ajuste.cor ?? this.cor;
    final tamanho = ajuste.tamanhoFonte ?? this.tamanho;
    return alvoLayout(
      context,
      comDica(dica, Icon(icone, color: cor, size: tamanho, semanticLabel: dica)),
      id: idLayout,
      nome: dica ?? 'Ícone',
      tipo: 'icone',
      propriedades: {
        'tamanhoFonte': tamanho ?? tema.size ?? 24,
        'cor': (cor ?? tema.color ?? Colors.black).toARGB32(),
      },
    );
  }
}

// --------------------------------------------------------------------------- //
// Caixa de marcar
// --------------------------------------------------------------------------- //
class Marcar extends StatelessWidget {
  const Marcar({
    super.key,
    this.idLayout,
    required this.valor,
    this.rotulo,
    this.filhoRotulo,
    this.aoMudar,
    this.desabilitado = false,
    this.dica,
    this.tresEstados = false,
    this.compacto = false,
    this.largura,
    this.estiloRotulo,
    this.sobreposicao,
    this.raioRespingo,
    this.rente = true,
    this.quebrar = false,
  });
  final bool? valor;
  final String? idLayout;
  final String? rotulo;

  /// Rótulo como controle (no lugar do texto).
  final Widget? filhoRotulo;
  final ValueChanged<bool?>? aoMudar;
  final bool desabilitado;
  final String? dica;
  final bool tresEstados;
  final bool compacto;
  final double? largura;
  final TextStyle? estiloRotulo;
  final Color? sobreposicao;
  final double? raioRespingo;

  /// Encosta a caixa na margem esquerda (padrão): desconta, no layout, a folga que o Checkbox
  /// deixa em volta do quadradinho, para alinhar com os títulos e campos de cima. Desligue só
  /// quando a caixa não começa a linha (no meio de uma linha, dentro de célula/ListTile) ou
  /// quando outro recuo já cuida do alinhamento.
  final bool rente;

  /// O rótulo quebra em mais linhas quando não cabe na largura disponível (use só onde a
  /// largura é limitada, como numa coluna ou num cartão; numa linha sem limite, deixe falso).
  final bool quebrar;

  /// Folga, de cada lado, entre a área de toque do Checkbox e o quadradinho desenhado.
  static double folga(BuildContext context) {
    final tema = Theme.of(context);
    final alvo =
        (tema.checkboxTheme.materialTapTargetSize ??
                tema.materialTapTargetSize) ==
            MaterialTapTargetSize.padded
        ? kMinInteractiveDimension
        : kMinInteractiveDimension - 8;
    final densidade = tema.checkboxTheme.visualDensity ?? tema.visualDensity;
    final lado = alvo + densidade.baseSizeAdjustment.dx;
    return ((lado - Checkbox.width) / 2).clamp(0, double.infinity).toDouble();
  }

  bool? get _seguinte {
    if (!tresEstados) return !(valor ?? false);
    if (valor == null) return false;
    if (valor == false) return true;
    return null;
  }

  /// Muda a caixa e deixa dito no log o que foi feito.
  void _mudar(BuildContext context, bool? v) {
    final r = rotulo?.trim() ?? '';
    final nome = r.isNotEmpty
        ? r
        : (() {
            final t = Trilha.textoDe(context);
            return t.isNotEmpty ? t : (dica ?? idLayout ?? 'caixa sem rótulo');
          })();
    final feito = v == true
        ? 'marcou'
        : v == false
        ? 'desmarcou'
        : 'deixou indefinida';
    Trilha.acao(context, '$feito a caixa "$nome"');
    aoMudar?.call(v);
  }

  @override
  Widget build(BuildContext context) {
    final id =
        idLayout ??
        context.dependOnInheritedWidgetOfExactType<ItemLayoutScope>()?.chave;
    final ajuste = ajusteLayout(context, id);
    final ativo = aoMudar != null && !desabilitado && !travado(context);
    final estilo = PadraoControles.rotulo.merge(estiloRotulo);
    final caixa = _Aura(
      ativo: ativo,
      marcado: valor != false && (valor != null || tresEstados),
      cor: sobreposicao,
      raio: raioRespingo,
      child: Checkbox(
        mouseCursor: ativo ? SystemMouseCursors.click : SystemMouseCursors.basic,
        side: const WidgetStateBorderSide.fromMap({
          WidgetState.any: BorderSide(color: PadraoControles.borda),
        }),
        shape: FormaControle(densidade: MediaQuery.devicePixelRatioOf(context)),
        autofocus: false,
        value: tresEstados ? valor : (valor ?? false),
        isError: false,
        splashRadius: raioRespingo,
        // O halo do mouse fica na _Aura. Mantém o indicador de foco do teclado.
        overlayColor: WidgetStateProperty.resolveWith(
          (estados) => estados.contains(WidgetState.focused)
              ? sobreposicao
              : Colors.transparent,
        ),
        tristate: tresEstados,
        onChanged: ativo
            ? (v) => Diagnostico.acionar(id, () => _mudar(context, v))
            : null,
      ),
    );
    Widget w = caixa;
    if (rotulo != null || filhoRotulo != null) {
      final larguraDefinida = (ajuste.largura ?? largura) != null;
      final Widget r =
          filhoRotulo ??
          Text(
            ajuste.exibir(rotulo!),
            style: estilo,
            textAlign: ajuste.alinhamento,
            maxLines: larguraDefinida ? 1 : null,
            overflow: larguraDefinida ? TextOverflow.ellipsis : null,
          );
      w = MergeSemantics(
        child: MouseRegion(
          cursor: ativo ? SystemMouseCursors.click : SystemMouseCursors.basic,
          child: GestureDetector(
            onTap: ativo
                ? () => Diagnostico.acionar(id, () => _mudar(context, _seguinte))
                : null,
            child: Row(
              mainAxisSize: compacto ? MainAxisSize.min : MainAxisSize.max,
              children: [
                caixa,
                if (larguraDefinida || quebrar) Flexible(child: r) else r,
              ],
            ),
          ),
        ),
      );
    }
    if (rente) {
      w = PuxarEsquerda(recuo: folga(context), child: w);
    }
    return alvoLayout(
      context,
      comTamanho(
        comDica(dica, w),
        largura: ajuste.largura ?? largura,
        altura: ajuste.altura,
      ),
      id: id,
      nome: rotulo ?? 'Checkbox',
      tipo: 'checkbox',
      propriedades: propriedadesTexto(
        context,
        ajuste.exibir(rotulo ?? ''),
        estilo: estilo,
        alinhamento: ajuste.alinhamento ?? TextAlign.start,
      ),
    );
  }
}

/// Realce redondo do hover/clique de uma caixa de marcar, desenhado na camada de cima da janela
/// (OverlayPortal) e preso à caixa: nunca é cortado pela borda de um cartão ou de uma rolagem,
/// mesmo com a caixa encostada na margem, e não exige alargar nada.
class _Aura extends StatefulWidget {
  const _Aura({
    required this.ativo,
    required this.marcado,
    required this.child,
    this.cor,
    this.raio,
  });
  final bool ativo;
  final bool marcado;
  final Color? cor;
  final double? raio;
  final Widget child;

  @override
  State<_Aura> createState() => _AuraState();
}

class _AuraState extends State<_Aura> {
  final _link = LayerLink();
  final _portal = OverlayPortalController();
  bool _sobre = false;
  bool _apertado = false;

  void _atualizar() {
    if (!mounted) return;
    final mostrar = widget.ativo && (_sobre || _apertado);
    if (mostrar && !_portal.isShowing) {
      _portal.show();
    } else if (!mostrar && _portal.isShowing) {
      _portal.hide();
    }
    setState(() {});
  }

  @override
  void didUpdateWidget(_Aura antigo) {
    super.didUpdateWidget(antigo);
    if (!widget.ativo && _portal.isShowing) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && !widget.ativo && _portal.isShowing) _portal.hide();
      });
    }
  }

  @override
  Widget build(BuildContext context) => MouseRegion(
    onEnter: (_) {
      _sobre = true;
      _atualizar();
    },
    onExit: (_) {
      _sobre = false;
      _apertado = false;
      _atualizar();
    },
    child: Listener(
      onPointerDown: (_) {
        _apertado = true;
        _atualizar();
      },
      onPointerUp: (_) {
        _apertado = false;
        _atualizar();
      },
      onPointerCancel: (_) {
        _apertado = false;
        _atualizar();
      },
      child: OverlayPortal(
        controller: _portal,
        overlayChildBuilder: (context) {
          final esquema = Theme.of(context).colorScheme;
          final raio = widget.raio ?? kRadialReactionRadius;
          final base = widget.marcado ? esquema.primary : esquema.onSurface;
          final cor =
              widget.cor ?? base.withValues(alpha: _apertado ? 0.12 : 0.08);
          return Positioned(
            left: 0,
            top: 0,
            child: CompositedTransformFollower(
              link: _link,
              showWhenUnlinked: false,
              targetAnchor: Alignment.center,
              followerAnchor: Alignment.center,
              child: IgnorePointer(
                child: Container(
                  width: raio * 2,
                  height: raio * 2,
                  decoration: BoxDecoration(color: cor, shape: BoxShape.circle),
                ),
              ),
            ),
          );
        },
        child: CompositedTransformTarget(link: _link, child: widget.child),
      ),
    ),
  );
}

// --------------------------------------------------------------------------- //
// Divisórias, cartão, ícone
// --------------------------------------------------------------------------- //
Widget divisor({double? altura, double? espessura, Color? cor}) =>
    LinhaControle(espaco: altura ?? 16, cor: cor ?? PadraoControles.separador);

Widget divisorVertical({double? largura, double? espessura, Color? cor}) =>
    LinhaControle(
      vertical: true,
      espaco: largura ?? 16,
      cor: cor ?? PadraoControles.separador,
    );

Widget cartao(
  Widget conteudo, {
  double? elevacao,
  Color? cor,
  EdgeInsetsGeometry? margem,
  Clip? recorte,
}) => Card(
  elevation: elevacao,
  margin: margem,
  semanticContainer: true,
  borderOnForeground: true,
  color: cor,
  clipBehavior: recorte,
  child: conteudo,
);

/// Ícone que GIRA enquanto um trabalho corre. Parado, custa zero; ao parar, segue até a
/// próxima posição de repouso (meia volta para ícones simétricos, uma volta para os demais).
class Giro extends ChangeNotifier {
  Giro({this.meiaVolta = false});
  final bool meiaVolta;

  static const _voltaS = 1.1;
  static const _folgaS = 0.08;

  bool girando = false;
  double angulo = 0;
  Duration duracao = Duration.zero;
  DateTime _fim = DateTime.now();
  int _serie = 0;
  bool _descartado = false;

  double get _passo => meiaVolta ? math.pi : 2 * math.pi;

  double _falta() {
    final f = _fim.difference(DateTime.now()).inMicroseconds / 1e6;
    return f < 0 ? 0 : f;
  }

  void _mandar(double duracaoS) {
    _fim = DateTime.now().add(Duration(microseconds: (duracaoS * 1e6).round()));
    final ms = (duracaoS * 1000).round();
    duracao = Duration(milliseconds: ms < 1 ? 1 : ms);
    if (!_descartado) notifyListeners();
  }

  void _maisUmaVolta() {
    final falta = _falta();
    angulo += 2 * math.pi;
    _mandar(_voltaS + falta);
  }

  Future<void> _manter(int serie) async {
    while (true) {
      final espera = _falta() - _folgaS;
      await Future<void>.delayed(
        Duration(microseconds: ((espera < 0.05 ? 0.05 : espera) * 1e6).round()),
      );
      if (serie != _serie || _descartado) return;
      _maisUmaVolta();
    }
  }

  void girar() {
    if (girando) return;
    girando = true;
    _serie++;
    _maisUmaVolta();
    unawaited(_manter(_serie));
  }

  void parar() {
    if (!girando) return;
    girando = false;
    _serie++;
    const w = 2 * math.pi / _voltaS;
    final onde = angulo - w * _falta();
    angulo = ((onde / _passo + 1e-6).floor() + 1) * _passo;
    _mandar((angulo - onde) / w);
  }

  @override
  void dispose() {
    _descartado = true;
    _serie++;
    super.dispose();
  }
}

class IconeGiratorio extends StatelessWidget {
  const IconeGiratorio(
    this.giro,
    this.icone, {
    super.key,
    this.tamanho,
    this.cor,
  });
  final Giro giro;
  final IconData icone;
  final double? tamanho;
  final Color? cor;

  @override
  Widget build(BuildContext context) => RepaintBoundary(
    child: ListenableBuilder(
      listenable: giro,
      builder: (context, filho) => TweenAnimationBuilder<double>(
        tween: Tween<double>(end: giro.angulo),
        duration: giro.duracao,
        curve: Curves.linear,
        builder: (context, valor, filho) => Transform.rotate(
          angle: valor,
          alignment: Alignment.center,
          child: filho,
        ),
        child: filho,
      ),
      child: Icon(icone, size: tamanho, color: cor),
    ),
  );
}

// --------------------------------------------------------------------------- //
// Lista suspensa
// --------------------------------------------------------------------------- //
class Opcao {
  const Opcao(
    this.chave,
    this.texto, {
    this.legado = false,
    this.desabilitada = false,
    this.naLista,
    this.cor,
  });
  final String chave;

  /// O que o campo mostra com esta opção escolhida.
  final String texto;

  /// Valor guardado que já não faz parte da lista atual.
  final bool legado;
  final bool desabilitada;

  /// O que a lista aberta mostra, quando difere do texto do campo.
  final String? naLista;

  /// Cor do texto na lista aberta: em verde, a opção que cria algo novo ("Incluir conta
  /// manual…"); `null` = a do tema.
  final Color? cor;

  @override
  bool operator ==(Object other) =>
      other is Opcao &&
      other.chave == chave &&
      other.texto == texto &&
      other.legado == legado &&
      other.desabilitada == desabilitada &&
      other.naLista == naLista &&
      other.cor == cor;

  @override
  int get hashCode => Object.hash(chave, texto, legado, desabilitada, naLista, cor);
}

List<Opcao> opcoesDe(Iterable<(String, String)> pares) => [
  for (final (c, t) in pares) Opcao(c, t),
];

/// A lista com o código em uso no topo quando ele não faz parte dela (tabela tributária de
/// outra versão ou data): o valor salvo continua escolhido e visível.
List<Opcao> comCodigoEmUso(List<Opcao> opcoes, String? valor) =>
    valor == null || valor.isEmpty || opcoes.any((o) => o.chave == valor)
    ? opcoes
    : [Opcao(valor, '$valor - Fora da tabela em uso', legado: true), ...opcoes];

/// Estado de uma lista suspensa que a tela muda por conta própria (valor, texto digitado,
/// opções): a lista se redesenha a cada [avisar].
class Suspensa extends ChangeNotifier {
  Suspensa({String? valor, List<Opcao> opcoes = const [], String? texto})
    : _valor = (valor == null || valor.isEmpty) ? null : valor,
      _opcoes = opcoes,
      texto = texto;

  String? _valor;
  List<Opcao> _opcoes;

  /// Texto mostrado no campo; nulo = o da opção escolhida.
  String? texto;
  String? dica;

  /// Valor de quando o campo ganhou o foco (para devolver se nada for escolhido).
  String? anterior;
  bool temAnterior = false;
  int ciclo = 0;
  final FocusNode foco = FocusNode();

  String? get valor => _valor;
  List<Opcao> get opcoes => _opcoes;

  set opcoes(List<Opcao> o) {
    _opcoes = o;
  }

  String textoDe(String? chave) {
    for (final o in _opcoes) {
      if (o.chave == chave) return o.texto;
    }
    return '';
  }

  /// A opção cujo texto é exatamente o que está escrito no campo; nulo se nenhuma for (ou mais de uma).
  String? get escrita {
    final escrito = (texto ?? '').trim();
    if (escrito.isEmpty) return null;
    final iguais = [
      for (final o in _opcoes)
        if (!o.desabilitada && o.texto.trim() == escrito) o.chave,
    ];
    return iguais.length == 1 ? iguais.first : null;
  }

  /// Troca o valor e o texto mostrado (como quem escolhe um item).
  void por(String? valor) {
    _valor = (valor == null || valor.isEmpty) ? null : valor;
    anterior = _valor;
    temAnterior = true;
    texto = textoDe(_valor);
  }

  /// Só o valor, sem mexer no texto digitado.
  void porValorCru(String? valor) {
    _valor = (valor == null || valor.isEmpty) ? null : valor;
  }

  void avisar() => notifyListeners();

  @override
  void dispose() {
    foco.dispose();
    super.dispose();
  }
}

class ListaSuspensa extends StatefulWidget {
  const ListaSuspensa({
    super.key,
    this.idLayout,
    required this.estado,
    this.rotulo,
    required this.largura,
    this.editavel = false,
    this.emTabela = false,
    this.altura,
    this.filtrar = false,
    this.buscar = true,
    this.desabilitado = false,
    this.comErro = false,
    this.alturaMenu = 200,
    this.larguraMenu,
    this.tamanhoTexto,
    this.estiloRotulo,
    this.denso = false,
    this.substituirAoFocar = false,
    this.preservarSelecaoAoBuscar = false,
    this.aoSelecionar,
    this.aoTexto,
    this.aoFocar,
    this.aoDesfocar,
    this.dicaCampo,
    this.padding,
    this.rotuloSemResultados,
    this.aoSemResultados,
    this.pesquisar,
  });

  final String? rotuloSemResultados;
  final VoidCallback? aoSemResultados;

  /// Para listas grandes demais (os municípios): o menu mostra o que esta pesquisa devolve para o
  /// texto digitado, e as opções do [estado] guardam só a escolhida.
  final List<Opcao> Function(String texto)? pesquisar;
  final Suspensa estado;
  final String? rotulo;
  final double largura;

  /// Dá para escrever no campo, para pesquisar. A escolha só vale com o texto inteiro dela: apagar ou
  /// mudar uma letra é procurar outra, e o [estado] fica sem valor (com [substituirAoFocar], a
  /// anterior volta ao sair). Ao sair, o texto de uma opção escrito por inteiro vale como escolha;
  /// quem tem regra própria para a saída passa [aoDesfocar].
  final bool editavel;
  final bool emTabela;
  final double? altura;
  final bool filtrar;
  final bool buscar;
  final bool desabilitado;

  /// Borda e rótulo em vermelho: o valor tem erro (a mensagem vai no toast).
  final bool comErro;
  final double? alturaMenu;
  final double? larguraMenu;
  final double? tamanhoTexto;
  final TextStyle? estiloRotulo;
  final bool denso;

  /// Ao ganhar o foco o campo esvazia (para digitar a busca); saindo sem escolher, volta o
  /// valor anterior.
  final bool substituirAoFocar;
  /// Mantém o código confirmado enquanto o texto está sendo usado para buscar.
  final bool preservarSelecaoAoBuscar;
  final ValueChanged<String?>? aoSelecionar;
  final ValueChanged<String>? aoTexto;
  final VoidCallback? aoFocar;
  final VoidCallback? aoDesfocar;
  final String? dicaCampo;
  final EdgeInsetsGeometry? padding;

  final String? idLayout;

  @override
  State<ListaSuspensa> createState() => _ListaSuspensaState();
}

class _ListaSuspensaState extends State<ListaSuspensa> {
  late final TextEditingController _texto;
  String? _valor;
  bool _calado = false;

  // Os itens do menu, refeitos só quando as opções (ou a trava) mudam.
  List<Opcao>? _itensDe;
  bool _itensInertes = false;
  List<ItemSuspenso> _itens = const [];
  int _chaveDosItens = 0;

  // Lista de pesquisa: o último resultado (as setas e o redesenho não pesquisam de novo). Vale
  // enquanto a opção escolhida for a mesma.
  String? _pesquisado;
  List<Opcao>? _pesquisadoCom;
  List<Opcao> _achados = const [];
  List<ItemSuspenso> _itensAchados = const [];

  List<ItemSuspenso> _pesquisar(String texto) {
    if (_pesquisado != texto || !identical(_pesquisadoCom, e.opcoes)) {
      _pesquisado = texto;
      _pesquisadoCom = e.opcoes;
      _achados = widget.pesquisar!(texto);
      _itensAchados = [
        for (final o in _achados)
          ItemSuspenso(
            enabled: !o.desabilitada,
            value: o.chave,
            label: o.texto,
            naLista: o.naLista,
            cor: o.cor,
          ),
      ];
    }
    return _itensAchados;
  }

  Suspensa get e => widget.estado;

  @override
  void initState() {
    super.initState();
    _valor = e.valor;
    _texto = TextEditingController(text: e.texto ?? _valor ?? '');
    _texto.addListener(_textoMudou);
    e.foco.addListener(_focoMudou);
    e.addListener(_estadoMudou);
  }

  @override
  void didUpdateWidget(covariant ListaSuspensa antigo) {
    super.didUpdateWidget(antigo);
    if (antigo.estado != widget.estado) {
      antigo.estado.foco.removeListener(_focoMudou);
      antigo.estado.removeListener(_estadoMudou);
      e.foco.addListener(_focoMudou);
      e.addListener(_estadoMudou);
    }
  }

  @override
  void dispose() {
    e.foco.removeListener(_focoMudou);
    e.removeListener(_estadoMudou);
    _texto.dispose();
    super.dispose();
  }

  void _estadoMudou() {
    if (mounted) setState(() {});
  }

  void _textoMudou() {
    if (_calado) return;
    if (_texto.text != e.texto) {
      e.texto = _texto.text;
      if (widget.editavel &&
          !widget.substituirAoFocar &&
          e.valor != null &&
          _texto.text != e.textoDe(e.valor)) {
        _valor = null; // o texto fica: é a pesquisa
        e.porValorCru(null);
      }
      widget.aoTexto?.call(_texto.text);
    }
  }

  void _escolher(String? escolha) {
    final texto = e.textoDe(escolha);
    final lista = widget.rotulo ?? widget.dicaCampo ?? widget.idLayout ?? 'lista';
    Trilha.acao(
      context,
      escolha == null
          ? 'limpou a lista "$lista"'
          : 'escolheu "${texto.isEmpty ? escolha : texto}" na lista "$lista"',
    );
    _valor = escolha;
    e.porValorCru(escolha);
    widget.aoSelecionar?.call(escolha);
  }

  void _porTexto(String t) {
    _calado = true;
    _texto.value = TextEditingValue(
      text: t,
      selection: TextSelection.collapsed(offset: t.length),
    );
    _calado = false;
    e.texto = t;
  }

  void _focoMudou() {
    if (e.foco.hasFocus) {
      if (widget.substituirAoFocar) {
        e.ciclo++;
        if (e.valor != null || !e.temAnterior) {
          e.anterior = e.valor;
          e.temAnterior = true;
        }
        if (e.valor != null) {
          if (!widget.preservarSelecaoAoBuscar) e.porValorCru(null);
          e.texto = '';
          e.avisar();
        }
      }
      widget.aoFocar?.call();
    } else {
      if (widget.substituirAoFocar) {
        final anterior = e.anterior;
        final ciclo = e.ciclo;
        // Uma escolha no menu pode chegar depois da perda do foco; um foco novo cancela.
        Timer(const Duration(milliseconds: 350), () {
          if (!mounted || e.ciclo != ciclo) return;
          var escolhido = widget.preservarSelecaoAoBuscar
              ? e.valor
              : e.valor ?? anterior;
          final rotulo = e.textoDe(escolhido);
          if (escolhido != null && rotulo.isEmpty) escolhido = null;
          if (e.valor != escolhido || (e.texto ?? '') != rotulo) {
            e.por(escolhido);
            e.avisar();
          }
        });
      } else if (widget.editavel && widget.aoDesfocar == null && e.valor == null) {
        final escrita = e.escrita;
        if (escrita != null) _escolher(escrita);
      }
      widget.aoDesfocar?.call();
    }
  }

  @override
  Widget build(BuildContext context) {
    final tema = Theme.of(context);
    final ajuste = ajusteLayout(context, widget.idLayout);
    final corErro = widget.comErro ? tema.colorScheme.error : null;
    final InputBorder contorno = widget.emTabela
        ? InputBorder.none
        : ContornoCampo(
            densidade: MediaQuery.devicePixelRatioOf(context),
            borderSide: BorderSide(color: corErro ?? PadraoControles.borda),
          );
    final inerte = widget.desabilitado || travado(context);
    if (!identical(_itensDe, e.opcoes) || _itensInertes != inerte) {
      _itensDe = e.opcoes;
      _itensInertes = inerte;
      _itens = [
        for (final o in e.opcoes)
          ItemSuspenso(
            enabled: !(inerte || o.desabilitada),
            value: o.chave,
            label: o.texto,
            naLista: o.naLista,
            cor: o.cor,
          ),
      ];
      // Opções diferentes (valor ou texto) = lista suspensa nova, com o menu fechado.
      // Na lista de pesquisa as opções são só a escolhida: trocá-la não recomeça a lista.
      _chaveDosItens = widget.pesquisar != null
          ? 0
          : Object.hashAll(_itens.map((o) => Object.hash(o.value, o.label)));
    }
    final opcoes = _itens;
    String? valor = e.valor;
    ItemSuspenso? escolhida;
    for (final o in opcoes) {
      if (o.value == valor) {
        escolhida = o;
        break;
      }
    }
    valor = escolhida?.value;

    if (_valor != valor) {
      if (valor == null) {
        if (_valor != null && _texto.text.isNotEmpty) _porTexto('');
      } else {
        final rotulo = escolhida?.label ?? e.texto ?? valor;
        if (_texto.text != rotulo) _porTexto(rotulo);
      }
      _valor = valor;
    }

    // O texto também pode ser limpo sem mudar a seleção (ela já era nula
    // quando o usuário digitou algo que não existe na lista).
    final textoExterno = e.texto;
    if (textoExterno != null && _texto.text != textoExterno) {
      _porTexto(textoExterno);
    }

    TextStyle? estiloTexto;
    if (widget.tamanhoTexto != null) {
      estiloTexto = (tema.dropdownMenuTheme.textStyle ?? const TextStyle())
          .copyWith(
            fontSize: widget.tamanhoTexto,
            color: tema.colorScheme.onSurface,
          );
    }
    estiloTexto = ajuste.estilo(estiloTexto ?? const TextStyle());
    e.foco.canRequestFocus = widget.editavel;

    final menu = MenuSuspenso(
      nomeNaTrilha: widget.rotulo ?? widget.dicaCampo ?? widget.idLayout,
      emptyActionLabel: widget.rotuloSemResultados,
      onEmptyAction: widget.aoSemResultados,
      key: ValueKey<int>(_chaveDosItens),
      enabled: !inerte,
      focusNode: e.foco,
      controller: _texto,
      initialSelection: valor,
      enableFilter: widget.filtrar,
      enableSearch: widget.buscar,
      pesquisar: widget.pesquisar == null ? null : _pesquisar,
      menuHeight: widget.alturaMenu,
      label: widget.emTabela || ajuste.oculto || widget.rotulo == null
          ? null
          : Tooltip(
              message: ajuste.exibir(widget.rotulo!),
              child: Text(
                ajuste.exibir(widget.rotulo!),
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
              ),
            ),
      textStyle: estiloTexto,
      textAlign: ajuste.alinhamento ?? TextAlign.start,
      width: ajuste.largura ?? widget.largura,
      hintText: widget.dicaCampo,
      menuWidth: widget.larguraMenu,
      // (a lista não herda a decoração do tema: altura e rótulo na borda são repassados aqui)
      inputDecorationTheme: InputDecorationTheme(
        filled: false,
        border: contorno,
        enabledBorder: contorno,
        focusedBorder: contorno,
        disabledBorder: contorno,
        errorBorder: contorno,
        focusedErrorBorder: contorno,
        labelStyle: PadraoControles.rotulo.copyWith(color: corErro),
        isDense: widget.denso || tema.inputDecorationTheme.isDense,
        contentPadding:
            widget.padding ??
            (widget.emTabela
                ? const EdgeInsets.symmetric(horizontal: 6, vertical: 8)
                : tema.inputDecorationTheme.contentPadding),
        floatingLabelStyle: PadraoControles.rotuloFlutuante.copyWith(color: corErro),
      ).data,
      onSelected: inerte
          ? null
          : (String? escolha) {
              if (widget.pesquisar != null && escolha != null) {
                final achado = _achados.where((o) => o.chave == escolha).firstOrNull;
                if (achado != null) e.opcoes = [achado];
              }
              _escolher(escolha);
            },
      entries: opcoes,
    );
    // O botão da setinha ocupa a altura do campo menos a folga de 4 em volta: sem isto ele (40,
    // mais a folga) é que mandaria na altura da lista.
    final setinha = IconButtonTheme(
      data: IconButtonThemeData(
        style: (IconButtonTheme.of(context).style ?? const ButtonStyle()).merge(
          _setinhaDaLista,
        ),
      ),
      child: menu,
    );
    return alvoLayout(
      context,
      comTamanho(
        comDica(e.dica, setinha),
        largura: ajuste.largura ?? widget.largura,
        altura: Medida.campo,
      ),
      id: widget.idLayout,
      nome: widget.rotulo ?? 'Lista',
      tipo: 'campo',
      propriedades: {
        ...propriedadesTexto(
          context,
          ajuste.exibir(widget.rotulo ?? ''),
          estilo: tema.textTheme.bodyLarge?.merge(estiloTexto),
          alinhamento: ajuste.alinhamento ?? TextAlign.start,
        ),
        'alturaUniforme': true,
      },
    );
  }
}

const _setinhaDaLista = ButtonStyle(
  fixedSize: WidgetStatePropertyAll<Size?>(Size.square(Medida.campo - 8)),
  minimumSize: WidgetStatePropertyAll<Size?>(Size.zero),
  padding: WidgetStatePropertyAll<EdgeInsetsGeometry?>(EdgeInsets.zero),
  tapTargetSize: MaterialTapTargetSize.shrinkWrap,
  visualDensity: VisualDensity.standard,
);

// --------------------------------------------------------------------------- //
// Abas
// --------------------------------------------------------------------------- //
/// Barra de abas (rolável, alinhada à esquerda) com os painéis embaixo, ocupando o resto.
class Abas extends StatefulWidget {
  const Abas({
    super.key,
    required this.rotulos,
    required this.paineis,
    this.inicial = 0,
    this.aoMudar,
    this.aoCriar,
    this.secundaria = false,
    this.desabilitadas = const {},
    this.calha = 0,
    this.iconeAoLado = false,
    this.idLayout,
  });

  /// (rótulo, ícone opcional) de cada aba.
  final List<(String, IconData?)> rotulos;

  /// O ícone à esquerda do rótulo, numa barra da altura das abas sem ícone (o normal é em cima dele).
  final bool iconeAoLado;
  final List<Widget> paineis;
  final int inicial;
  final ValueChanged<int>? aoMudar;

  /// Barra de sub-abas (as de dentro de uma aba).
  final bool secundaria;

  /// Abas que não se deixam escolher: o clique volta para a que estava.
  final Set<int> desabilitadas;

  /// Entrega o controlador (para quem precisa trocar de aba por conta própria).
  final ValueChanged<TabController>? aoCriar;

  /// Folga à direita da barra das abas, para os painéis que rolam: a barra de rolagem deles
  /// fica nela, fora dos cartões, e a barra das abas termina onde termina o conteúdo.
  final double calha;

  /// O editor de layout ajusta a fonte, a cor da aba aberta e o fundo da barra das abas.
  final String? idLayout;

  @override
  State<Abas> createState() => _AbasState();
}

class _AbasState extends State<Abas> with TickerProviderStateMixin {
  late final TabController _c = TabController(
    length: widget.rotulos.length,
    initialIndex: widget.inicial.clamp(0, widget.rotulos.length - 1),
    vsync: this,
    animationDuration: const Duration(milliseconds: 100),
  );

  @override
  void initState() {
    super.initState();
    _anotada = _c.index;
    _c.addListener(_mudou);
    widget.aoCriar?.call(_c);
  }

  void _mudou() {
    if (_c.indexIsChanging) return;
    if (mounted && _c.index != _anotada) {
      _anotada = _c.index;
      Trilha.acao(context, 'abriu a aba "${widget.rotulos[_c.index].$1}"');
    }
    widget.aoMudar?.call(_c.index);
  }

  /// A aba que o log já deu como aberta (o controlador avisa mais de uma vez por troca).
  int _anotada = 0;

  @override
  void dispose() {
    _c.removeListener(_mudou);
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final inerte = travado(context);
    final tema = Theme.of(context);
    final ajuste = ajusteLayout(context, widget.idLayout);
    final comIcone = widget.rotulos.any((r) => r.$2 != null);
    // Cada aba desenha o próprio realce e o próprio cursor: a desabilitada fica apagada, sem
    // realce de hover e sem mãozinha em toda a área dela (não só no texto).
    final abas = [
      for (final (i, (rotulo, icone)) in widget.rotulos.indexed)
        Tab(
          height: comIcone && !widget.iconeAoLado ? 72 : 46,
          child: _ItemAba(
            rotulo: rotulo,
            icone: icone,
            aoLado: widget.iconeAoLado,
            desabilitada: widget.desabilitadas.contains(i) || inerte,
          ),
        ),
    ];
    void aoTocar(int i) {
      final rotulo = widget.rotulos[i].$1;
      if (!widget.desabilitadas.contains(i)) {
        // Dito no toque (a troca só avisa depois da animação).
        Trilha.acao(
          context,
          i == _anotada
              ? 'clique na aba "$rotulo", que já estava aberta'
              : 'abriu a aba "$rotulo"',
        );
        _anotada = i;
        return;
      }
      Trilha.acao(context, 'clique na aba desabilitada "$rotulo"');
      final volta = _c.previousIndex.clamp(0, _c.length - 1);
      if (volta != _c.index) _c.index = volta;
    }

    // O realce de hover e o de toque vêm das abas; o do foco pelo teclado continua na barra.
    final realce = WidgetStateProperty.resolveWith<Color?>(
      (estados) => estados.contains(WidgetState.focused)
          ? tema.colorScheme.onSurface.withValues(alpha: 0.12)
          : Colors.transparent,
    );
    final corAberta = ajuste.cor;
    final estiloRotulo = ajuste.temFonte
        ? ajuste.estilo(tema.textTheme.titleSmall ?? const TextStyle())
        : null;
    Widget barra = widget.secundaria
        ? TabBar.secondary(
            controller: _c,
            dividerHeight: 0,
            tabAlignment: TabAlignment.start,
            isScrollable: true,
            indicatorWeight: 2.0,
            indicatorPadding: EdgeInsets.zero,
            labelPadding: EdgeInsets.zero,
            overlayColor: realce,
            splashFactory: NoSplash.splashFactory,
            mouseCursor: SystemMouseCursors.basic,
            labelColor: corAberta,
            indicatorColor: corAberta,
            labelStyle: estiloRotulo,
            unselectedLabelStyle: estiloRotulo,
            onTap: aoTocar,
            onHover: (_, _) {},
            tabs: abas,
          )
        : TabBar(
            controller: _c,
            dividerHeight: 0,
            tabAlignment: TabAlignment.start,
            isScrollable: true,
            indicatorWeight: 2.0,
            // A folga das abas agora é delas (por causa do realce): o traço continua só embaixo
            // do rótulo, como antes.
            indicatorSize: TabBarIndicatorSize.tab,
            indicatorPadding: const EdgeInsets.symmetric(horizontal: 16),
            labelPadding: EdgeInsets.zero,
            overlayColor: realce,
            splashFactory: NoSplash.splashFactory,
            mouseCursor: SystemMouseCursors.basic,
            labelColor: corAberta,
            indicatorColor: corAberta,
            labelStyle: estiloRotulo,
            unselectedLabelStyle: estiloRotulo,
            onTap: aoTocar,
            onHover: (_, _) {},
            tabs: abas,
          );
    if (ajuste.fundo != null) {
      barra = ColoredBox(color: ajuste.fundo!, child: barra);
    }
    final id = widget.idLayout;
    if (id != null) {
      barra = alvoLayout(
        context,
        barra,
        id: id,
        nome: 'Abas',
        tipo: 'abas',
        propriedades: {
          ...propriedadesTexto(
            context,
            '',
            estilo: estiloRotulo ?? tema.textTheme.titleSmall,
            cor: corAberta ?? tema.colorScheme.primary,
          ),
          'fundo': (ajuste.fundo ?? Colors.transparent).toARGB32(),
          'somenteLargura': true,
          'somenteAltura': true,
        }..remove('texto'),
      );
    }
    final cabecalho = col([barra, divisor(altura: 1)], espaco: 0, justa: true);
    return col([
      widget.calha > 0
          ? Padding(
              padding: EdgeInsets.only(right: widget.calha),
              child: cabecalho,
            )
          : cabecalho,
      Expanded(
        child: TabBarView(
          controller: _c,
          clipBehavior: Clip.hardEdge,
          viewportFraction: 1.0,
          physics: inerte ? const NeverScrollableScrollPhysics() : null,
          children: widget.paineis,
        ),
      ),
    ], espaco: 0);
  }
}

/// Uma aba: ícone e rótulo, com realce de hover e mãozinha só quando ela pode ser aberta.
class _ItemAba extends StatefulWidget {
  const _ItemAba({
    required this.rotulo,
    required this.icone,
    required this.aoLado,
    required this.desabilitada,
  });

  final String rotulo;
  final IconData? icone;
  final bool aoLado, desabilitada;

  @override
  State<_ItemAba> createState() => _ItemAbaState();
}

class _ItemAbaState extends State<_ItemAba> {
  bool _sob = false;
  bool _apertada = false;

  @override
  void didUpdateWidget(_ItemAba antigo) {
    super.didUpdateWidget(antigo);
    if (widget.desabilitada) {
      _sob = false;
      _apertada = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    final cores = Theme.of(context).colorScheme;
    final apagado = cores.onSurface.withValues(alpha: 0.38);
    final desabilitada = widget.desabilitada;
    final realce = desabilitada || !_sob
        ? Colors.transparent
        : cores.onSurface.withValues(alpha: _apertada ? 0.12 : 0.08);
    final rotulo = Text(
      widget.rotulo,
      style: desabilitada ? TextStyle(color: apagado) : null,
    );
    final conteudo = widget.icone == null
        ? rotulo
        : widget.aoLado
        ? Row(
            mainAxisSize: MainAxisSize.min,
            spacing: 8,
            children: [
              Icon(widget.icone, size: 18, color: desabilitada ? apagado : null),
              rotulo,
            ],
          )
        : Column(
            mainAxisSize: MainAxisSize.min,
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              Padding(
                padding: const EdgeInsets.only(bottom: 2),
                child: Icon(
                  widget.icone,
                  color: desabilitada ? apagado : null,
                ),
              ),
              rotulo,
            ],
          );
    return MouseRegion(
      cursor: desabilitada
          ? SystemMouseCursors.basic
          : SystemMouseCursors.click,
      onEnter: desabilitada ? null : (_) => setState(() => _sob = true),
      onExit: (_) {
        if (_sob || _apertada) {
          setState(() {
            _sob = false;
            _apertada = false;
          });
        }
      },
      child: Listener(
        onPointerDown: desabilitada
            ? null
            : (_) => setState(() => _apertada = true),
        onPointerUp: desabilitada
            ? null
            : (_) => setState(() => _apertada = false),
        onPointerCancel: (_) {
          if (_apertada) setState(() => _apertada = false);
        },
        child: ColoredBox(
          color: realce,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: Center(widthFactor: 1, child: conteudo),
          ),
        ),
      ),
    );
  }
}

// --------------------------------------------------------------------------- //
// Texto de uma linha com dica quando cortado
// --------------------------------------------------------------------------- //
/// Texto de UMA linha que vira "…" quando não cabe em [largura]. Cortado, a dica do mouse
/// traz o valor inteiro; [propria] é o que a célula tem a dizer além do valor (cortada, a
/// dica traz os dois).
class TxCorte extends StatelessWidget {
  const TxCorte(
    this.valor, {
    super.key,
    required this.largura,
    this.tam,
    this.peso,
    this.cor,
    this.propria,
    this.alinhar = TextAlign.start,
    this.fonte,
    this.solto = false,
  });
  final String valor;

  /// Em [solto], a largura só serve para saber se o texto foi cortado (quem limita é a
  /// caixa em volta).
  final bool solto;
  final double largura;
  final double? tam;
  final FontWeight? peso;
  final Color? cor;
  final String? propria;
  final TextAlign alinhar;
  final String? fonte;

  @override
  Widget build(BuildContext context) {
    var cortado = false;
    if (valor.isNotEmpty) {
      final estilo = DefaultTextStyle.of(context).style
          .merge(TextStyle(fontSize: tam, fontWeight: peso, fontFamily: fonte));
      cortado =
          _LargurasMedidas.de(
            estilo,
            Directionality.of(context),
            MediaQuery.textScalerOf(context),
          ).largura(valor) >
          largura;
    }
    final p = propria;
    final String? dica = (p != null && p.isNotEmpty && cortado)
        ? '$valor\n$p'
        : ((p != null && p.isNotEmpty) ? p : (cortado ? valor : null));
    return Tx(
      valor,
      largura: solto ? null : largura,
      linhas: 1,
      corte: TextOverflow.ellipsis,
      tam: tam,
      peso: peso,
      cor: cor,
      alinhar: alinhar,
      fonte: fonte,
      dica: dica,
    );
  }
}

/// Largura (numa linha só) dos textos já medidos com um estilo: uma célula de tabela é
/// redesenhada muitas vezes com o mesmo texto, e medir de novo a cada vez dobrava o custo
/// de cada célula.
class _LargurasMedidas {
  _LargurasMedidas._(this.estilo, this.direcao, this.escala);
  final TextStyle estilo;
  final TextDirection direcao;
  final TextScaler escala;
  final Map<String, double> _larguras = {};

  static final List<_LargurasMedidas> _todas = [];

  static _LargurasMedidas de(
    TextStyle estilo,
    TextDirection direcao,
    TextScaler escala,
  ) {
    for (var i = _todas.length - 1; i >= 0; i--) {
      final m = _todas[i];
      if (m.direcao == direcao &&
          m.escala == escala &&
          (identical(m.estilo, estilo) || m.estilo == estilo)) {
        return m;
      }
    }
    if (_todas.length >= 12) _todas.removeAt(0);
    final nova = _LargurasMedidas._(estilo, direcao, escala);
    _todas.add(nova);
    return nova;
  }

  double largura(String valor) {
    final ja = _larguras[valor];
    if (ja != null) return ja;
    final medidor = TextPainter(
      text: TextSpan(text: valor, style: estilo),
      maxLines: 1,
      textDirection: direcao,
      textScaler: escala,
    )..layout();
    final l = medidor.width;
    medidor.dispose();
    if (_larguras.length >= 4000) _larguras.clear();
    return _larguras[valor] = l;
  }
}

// --------------------------------------------------------------------------- //
// Margem negativa à esquerda
// --------------------------------------------------------------------------- //
/// Puxa o conteúdo [recuo] pontos para a esquerda (e encolhe a própria largura na mesma
/// medida), como uma margem esquerda negativa.
class PuxarEsquerda extends SingleChildRenderObjectWidget {
  const PuxarEsquerda({super.key, required this.recuo, super.child});
  final double recuo;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderPuxar(recuo);

  @override
  void updateRenderObject(BuildContext context, _RenderPuxar r) {
    r.recuo = recuo;
  }
}

class _RenderPuxar extends RenderShiftedBox {
  _RenderPuxar(this._recuo) : super(null);
  double _recuo;
  set recuo(double v) {
    if (v == _recuo) return;
    _recuo = v;
    markNeedsLayout();
  }

  @override
  void performLayout() {
    final c = child;
    if (c == null) {
      size = constraints.smallest;
      return;
    }
    final largo = constraints.hasBoundedWidth
        ? constraints.copyWith(
            maxWidth: constraints.maxWidth + _recuo,
            minWidth:
                constraints.minWidth + _recuo > constraints.maxWidth + _recuo
                ? constraints.maxWidth + _recuo
                : constraints.minWidth,
          )
        : constraints;
    c.layout(largo, parentUsesSize: true);
    (c.parentData! as BoxParentData).offset = Offset(-_recuo, 0);
    final w = c.size.width - _recuo;
    size = constraints.constrain(Size(w < 0 ? 0 : w, c.size.height));
  }
}
