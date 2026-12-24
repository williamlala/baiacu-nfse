/// Painel com a cor passando um pouco da largura do conteúdo ("Mais campos" do Emitir): quem
/// está dentro continua alinhado com o resto da tela, e só o fundo ganha a margem.
library;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

/// Desenha o filho [lado] pontos mais largo de cada lado, sem mudar o espaço que ele ocupa. O
/// filho recua o conteúdo os mesmos [lado] pontos. Numa área rolável, ligue também a `sangria`
/// da `Rolagem`, ou a borda dela corta a margem.
class Sangria extends SingleChildRenderObjectWidget {
  const Sangria({super.key, required this.lado, super.child});
  final double lado;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderSangria(lado);

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) =>
      (renderObject as _RenderSangria).lado = lado;
}

class _RenderSangria extends RenderShiftedBox {
  _RenderSangria(this._lado) : super(null);
  double _lado;
  set lado(double v) {
    if (v == _lado) return;
    _lado = v;
    markNeedsLayout();
  }

  BoxConstraints _largas(BoxConstraints c) => c.copyWith(
    minWidth: c.minWidth == 0 ? 0 : c.minWidth + 2 * _lado,
    maxWidth: c.maxWidth + 2 * _lado,
  );

  Size _ocupado(BoxConstraints c, Size filho) => c.constrain(Size(filho.width - 2 * _lado, filho.height));

  @override
  double computeMinIntrinsicWidth(double height) => _menos(super.computeMinIntrinsicWidth(height));
  @override
  double computeMaxIntrinsicWidth(double height) => _menos(super.computeMaxIntrinsicWidth(height));
  @override
  double computeMinIntrinsicHeight(double width) => super.computeMinIntrinsicHeight(width + 2 * _lado);
  @override
  double computeMaxIntrinsicHeight(double width) => super.computeMaxIntrinsicHeight(width + 2 * _lado);
  double _menos(double v) => v > 2 * _lado ? v - 2 * _lado : 0;

  @override
  Size computeDryLayout(BoxConstraints constraints) =>
      child == null ? constraints.smallest : _ocupado(constraints, child!.getDryLayout(_largas(constraints)));

  @override
  void performLayout() {
    final filho = child;
    if (filho == null) {
      size = constraints.smallest;
      return;
    }
    filho.layout(_largas(constraints), parentUsesSize: true);
    size = _ocupado(constraints, filho.size);
    (filho.parentData! as BoxParentData).offset = Offset(-_lado, 0);
  }
}

/// O corte da área rolável, [lado] pontos além das laterais.
class CorteComSangria extends CustomClipper<Rect> {
  const CorteComSangria(this.lado);
  final double lado;

  @override
  Rect getClip(Size size) => Rect.fromLTRB(-lado, 0, size.width + lado, size.height);

  @override
  bool shouldReclip(CorteComSangria oldClipper) => oldClipper.lado != lado;
}
