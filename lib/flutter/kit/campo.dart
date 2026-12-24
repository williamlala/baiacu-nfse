/// Campo de texto do programa: o mesmo `TextFormField` com contorno de sempre.
///
/// - contorno neutro de um pixel físico e rótulo de tamanho fixo;
/// - largura padrão de 300 pontos quando ninguém diz outra;
/// - [mascara] roda a cada tecla: se ela muda o texto (maiúsculas, só dígitos, R$…), o campo é
///   reescrito com o cursor no fim;
/// - senha com o "olho" de revelar.
library;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../editor_layout.dart';
import '../estilo.dart' show Medida;
import '../trilha.dart';

import 'flet.dart' show comDica, travado;
import 'contorno_campo.dart';

class CampoTexto extends StatefulWidget {
  const CampoTexto({
    super.key,
    this.idLayout,
    required this.controle,
    this.rotulo,
    this.rotuloNaBorda,
    this.dicaRotulo = true,
    this.largura,
    this.altura,
    this.compacto = false,
    this.emTabela = false,
    this.expandir = false,
    this.senha = false,
    this.revelarSenha = false,
    this.focoInicial = false,
    this.somenteLeitura = false,
    this.desabilitado = false,
    this.maximo,
    this.ocultarContador = false,
    this.dica,
    this.mascara,
    this.aoMudar,
    this.aoEnviar,
    this.aoTocar,
    this.foco,
    this.alinhamento = TextAlign.start,
    this.estilo,
    this.tamanhoTexto,
    this.estiloRotulo,
    this.denso,
    this.preenchimento,
    this.variasLinhas = false,
    this.minLinhas = 1,
    this.maxLinhas,
    this.prefixo,
    this.iconePrefixo,
    this.sufixo,
    this.sufixoAtivo = false,
    this.textoSufixo,
    this.dicaMouse,
    this.erro,
    this.comErro = false,
    this.aoFocar,
    this.aoDesfocar,
    this.selecionarAoFocar = false,
  });

  final TextEditingController controle;
  final String? rotulo;
  final String? rotuloNaBorda;
  final bool dicaRotulo;
  final double? largura;
  final double? altura;

  /// Controles de paginação usam a altura compacta explicitamente.
  final bool compacto;

  /// A grade da tabela fornece o contorno e o cabeçalho da célula.
  final bool emTabela;
  final bool expandir;
  final bool senha;
  final bool revelarSenha;
  final bool focoInicial;
  final bool somenteLeitura;
  final bool desabilitado;
  final int? maximo;
  final bool ocultarContador;
  final String? dica;
  final String Function(String texto)? mascara;
  final ValueChanged<String>? aoMudar;
  final ValueChanged<String>? aoEnviar;
  final VoidCallback? aoTocar;
  final FocusNode? foco;
  final TextAlign alinhamento;
  final TextStyle? estilo;
  final double? tamanhoTexto;
  final TextStyle? estiloRotulo;
  final bool? denso;
  final EdgeInsetsGeometry? preenchimento;
  final bool variasLinhas;
  final int minLinhas;
  final int? maxLinhas;
  final String? prefixo;
  final Widget? iconePrefixo;
  final Widget? sufixo;

  /// Com o campo [desabilitado] (apagado), o [sufixo] continua clicável: o lápis que libera um
  /// valor travado, como a Data de emissão. O resto do campo segue sem reagir ao mouse. Numa
  /// região `Travar` o sufixo também trava.
  final bool sufixoAtivo;
  final Widget? textoSufixo;

  /// Dica do mouse (o balãozinho escuro).
  final String? dicaMouse;

  /// Mensagem de erro sob o campo.
  final String? erro;

  /// Borda e rótulo em vermelho, sem mensagem sob o campo (ela vai no toast).
  final bool comErro;
  final VoidCallback? aoFocar;
  final VoidCallback? aoDesfocar;
  final bool selecionarAoFocar;

  final String? idLayout;

  @override
  State<CampoTexto> createState() => _CampoTextoState();
}

class _CampoTextoState extends State<CampoTexto> {
  bool _revelada = false;
  bool _capsLock = HardwareKeyboard.instance.lockModesEnabled.contains(
    KeyboardLockMode.capsLock,
  );

  bool _teclaSenha(KeyEvent event) {
    final ativo = HardwareKeyboard.instance.lockModesEnabled.contains(
      KeyboardLockMode.capsLock,
    );
    if (mounted && ativo != _capsLock) {
      if (widget.senha) {
        setState(() => _capsLock = ativo);
      } else {
        _capsLock = ativo;
      }
    }
    return false;
  }

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_teclaSenha);
  }

  FocusNode? _focoProprio;

  FocusNode get _foco => widget.foco ?? (_focoProprio ??= FocusNode());
  FocusNode? _ouvido;
  bool _tinhaFoco = false;

  void _focoMudou() {
    final f = _ouvido;
    if (f == null || f.hasFocus == _tinhaFoco) return;
    _tinhaFoco = f.hasFocus;
    if (widget.rotuloNaBorda != null) setState(() {});
    if (_tinhaFoco) {
      if (mounted) {
        Trilha.acao(
          context,
          'foco no campo "${widget.rotulo ?? widget.rotuloNaBorda ?? widget.dica ?? widget.idLayout ?? 'sem rótulo'}"',
        );
      }
      if (widget.selecionarAoFocar) {
        widget.controle.selection = TextSelection(
          baseOffset: 0,
          extentOffset: widget.controle.text.length,
        );
      }
      widget.aoFocar?.call();
    } else {
      widget.aoDesfocar?.call();
    }
  }

  void _ouvir() {
    final f = _foco;
    if (identical(f, _ouvido)) return;
    _ouvido?.removeListener(_focoMudou);
    _ouvido = f..addListener(_focoMudou);
    _tinhaFoco = f.hasFocus;
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_teclaSenha);
    _ouvido?.removeListener(_focoMudou);
    _focoProprio?.dispose();
    super.dispose();
  }

  void _mudou(String texto) {
    final mascara = widget.mascara;
    if (mascara != null) {
      final novo = mascara(texto);
      if (novo != texto) {
        // Do mesmo tamanho (maiúsculas, por exemplo), o cursor fica onde estava.
        final antes = widget.controle.selection;
        widget.controle.value = TextEditingValue(
          text: novo,
          selection: novo.length == texto.length && antes.isValid
              ? antes
              : TextSelection.collapsed(offset: novo.length),
        );
        texto = novo;
      }
    }
    widget.aoMudar?.call(texto);
    if (widget.rotuloNaBorda != null) setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    _ouvir();
    final ajuste = ajusteLayout(context, widget.idLayout);
    final regiaoTravada = travado(context);
    final inerte = widget.desabilitado || regiaoTravada;
    final clicavel = widget.aoTocar != null;
    // O campo apagado ignora o mouse inteiro (padrão do Flutter); com sufixoAtivo, o clique
    // chega ao sufixo. Seleção desligada: o texto apagado não reage a arrastar.
    final soSufixo =
        widget.desabilitado && widget.sufixoAtivo && widget.sufixo != null && !regiaoTravada;
    // O campo apagado pinta o sufixo com a cor de desabilitado (IconTheme e IconButtonTheme do
    // decorador); o sufixo ativo volta às cores da tela, para não parecer desabilitado. O
    // TAMANHO continua o do decorador (18 no campo denso, 24 no normal): com o tema da tela o
    // lápis da Data de emissão saía com 24, maior que o calendário dos campos ao lado.
    final tamanhoIcone =
        (widget.denso ?? Theme.of(context).inputDecorationTheme.isDense) ? 18.0 : 24.0;
    final sufixo = soSufixo
        ? IconButtonTheme(
            data: IconButtonThemeData(
              style: (IconButtonTheme.of(context).style ?? const ButtonStyle())
                  .copyWith(iconSize: WidgetStatePropertyAll(tamanhoIcone)),
            ),
            child: IconTheme(
              data: IconTheme.of(context).copyWith(size: tamanhoIcone),
              child: widget.sufixo!,
            ),
          )
        : widget.sufixo;
    final corErro = widget.comErro ? Theme.of(context).colorScheme.error : null;
    final InputBorder contorno = widget.emTabela
        ? InputBorder.none
        : ContornoCampo(
            densidade: MediaQuery.devicePixelRatioOf(context),
            borderSide: BorderSide(color: corErro ?? PadraoControles.borda),
          );
    Widget? olho;
    if (widget.senha && widget.revelarSenha) {
      olho = MouseRegion(
        cursor: inerte ? SystemMouseCursors.basic : SystemMouseCursors.click,
        child: GestureDetector(
          child: Icon(_revelada ? Icons.visibility_off : Icons.visibility),
          onTap: inerte ? null : () => setState(() => _revelada = !_revelada),
        ),
      );
    }
    var estilo = widget.estilo ?? const TextStyle();
    if (widget.tamanhoTexto != null) {
      estilo = estilo.copyWith(fontSize: widget.tamanhoTexto);
    }
    estilo = ajuste.estilo(estilo);
    final varias = widget.variasLinhas;
    // Contador e erro ficam abaixo do contorno, sem comprimir a area de entrada.
    final temApoio =
        (widget.maximo != null && !widget.ocultarContador) ||
        (widget.erro?.isNotEmpty ?? false);
    final altura = varias
        ? ajuste.altura ?? widget.altura
        : temApoio
        ? null
        : widget.compacto
        ? widget.altura ?? Medida.controleDePagina
        : Medida.campo;
    final preencherAltura = varias && altura != null;
    final temRotulo =
        !widget.emTabela &&
        !ajuste.oculto &&
        (widget.rotulo != null || ajuste.substitui(''));
    Widget? rotulo;
    if (temRotulo) {
      final texto = ajuste.exibir(widget.rotulo ?? '');
      rotulo = Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Flexible(
            child: Text(
              widget.rotuloNaBorda != null &&
                      (_foco.hasFocus || widget.controle.text.isNotEmpty)
                  ? widget.rotuloNaBorda!
                  : texto,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
            ),
          ),
        ],
      );
      if (widget.dicaRotulo) rotulo = Tooltip(message: texto, child: rotulo);
    }
    Widget campo = TextFormField(
      controller: widget.controle,
      focusNode: _foco,
      style: estilo,
      autofocus: widget.focoInicial,
      enabled: !inerte,
      readOnly: widget.somenteLeitura,
      onTap: inerte ? null : widget.aoTocar,
      mouseCursor: clicavel && !inerte ? SystemMouseCursors.click : null,
      showCursor: clicavel && widget.somenteLeitura ? false : null,
      enableInteractiveSelection: !soSufixo && !(clicavel && widget.somenteLeitura),
      ignorePointers: soSufixo ? false : null,
      obscureText: widget.senha && !_revelada,
      obscuringCharacter: '•',
      textAlign: ajuste.alinhamento ?? widget.alinhamento,
      maxLength: widget.maximo,
      buildCounter: widget.ocultarContador
          ? (
              _, {
              required currentLength,
              required isFocused,
              required maxLength,
            }) => null
          : null,
      expands: preencherAltura,
      minLines: preencherAltura ? null : widget.minLinhas,
      maxLines: preencherAltura
          ? null
          : widget.maxLinhas ?? (varias ? null : 1),
      keyboardType: varias ? TextInputType.multiline : TextInputType.text,
      cursorWidth: 2.0,
      clipBehavior: Clip.hardEdge,
      scrollPadding: const EdgeInsets.all(20.0),
      onChanged: _mudou,
      onFieldSubmitted: varias ? null : widget.aoEnviar,
      decoration: InputDecoration(
        enabled: !inerte,
        contentPadding:
            widget.preenchimento ??
            (widget.emTabela
                ? const EdgeInsets.symmetric(horizontal: 6, vertical: 8)
                : null),
        isDense: widget.denso,
        label: rotulo,
        labelStyle: PadraoControles.rotulo.copyWith(
          color: corErro ?? widget.estiloRotulo?.color,
          fontSize: widget.estiloRotulo?.fontSize,
        ),
        floatingLabelStyle: PadraoControles.rotuloFlutuante.copyWith(
          color: corErro ?? widget.estiloRotulo?.color,
          fontSize: widget.estiloRotulo?.fontSize,
        ),
        border: contorno,
        enabledBorder: contorno,
        focusedBorder: contorno,
        disabledBorder: contorno,
        errorBorder: contorno,
        focusedErrorBorder: contorno,
        filled: false,
        hintText: widget.dica,
        hintStyle: widget.emTabela && widget.estilo?.color != null
            ? TextStyle(color: widget.estilo!.color)
            : null,
        errorText: widget.erro,
        prefixText: widget.prefixo,
        prefixIcon: widget.iconePrefixo,
        suffixIcon:
            sufixo ??
            (olho == null
                ? null
                : Padding(
                    padding: const EdgeInsets.only(right: 12),
                    child: olho,
                  )),
        suffix: widget.textoSufixo,
      ),
    );
    if (widget.senha) {
      // Nem com o "olho" aberto a senha vai para o log: só que o campo existe.
      campo = ForaDaTrilha(
        resumo: '${widget.rotulo ?? 'Senha'}: oculto',
        child: campo,
      );
      campo = Stack(
        clipBehavior: Clip.none,
        children: [
          campo,
          Positioned(
            right: -20,
            top: 0,
            width: 20,
            height: Medida.campo,
            child: Center(
              child: _capsLock
                  ? const Tooltip(
                      message: 'Caps Lock ativado',
                      child: Icon(Icons.circle, size: 7, color: Colors.orange),
                    )
                  : const SizedBox.shrink(),
            ),
          ),
        ],
      );
    }
    if (widget.expandir && ajuste.largura == null) {
      return alvoLayout(
        context,
        comDica(widget.dicaMouse, SizedBox(height: altura, child: campo)),
        id: widget.idLayout,
        nome: widget.rotulo ?? 'Campo',
        tipo: 'campo',
        propriedades: {
          ...propriedadesTexto(
            context,
            ajuste.exibir(widget.rotulo ?? ''),
            estilo: Theme.of(context).textTheme.bodyLarge?.merge(estilo),
            alinhamento: ajuste.alinhamento ?? widget.alinhamento,
          ),
          'alturaUniforme': !varias,
        },
      );
    }
    if ((ajuste.largura ?? widget.largura) == null) {
      campo = ConstrainedBox(
        constraints: const BoxConstraints.tightFor(width: 300),
        child: campo,
      );
    }
    campo = comDica(widget.dicaMouse, campo);
    if (altura != null ||
        ajuste.largura != null ||
        ajuste.altura != null ||
        widget.largura != null ||
        widget.altura != null) {
      campo = SizedBox(
        width: ajuste.largura ?? widget.largura,
        height: altura,
        child: campo,
      );
    }
    final resultado = alvoLayout(
      context,
      campo,
      id: widget.idLayout,
      nome: widget.rotulo ?? 'Campo',
      tipo: 'campo',
      propriedades: {
        ...propriedadesTexto(
          context,
          ajuste.exibir(widget.rotulo ?? ''),
          estilo: Theme.of(context).textTheme.bodyLarge?.merge(estilo),
          alinhamento: ajuste.alinhamento ?? widget.alinhamento,
        ),
        'alturaUniforme': !varias,
      },
    );
    return widget.expandir && ajuste.largura != null
        ? Align(
            alignment: Alignment.topLeft,
            widthFactor: 1,
            heightFactor: 1,
            child: resultado,
          )
        : resultado;
  }
}
