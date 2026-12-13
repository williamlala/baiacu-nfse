/// Protocolo de respostas do Rust, independente da biblioteca nativa.
library;

import 'dart:async';

class ErroNucleo implements Exception {
  ErroNucleo(this.tipo, this.msg, [this.dados]);
  final String tipo;
  final String msg;
  final Object? dados;

  bool get eValor => tipo == 'ValueError';

  @override
  String toString() => msg;
}

/// O que o Baiacu pelo navegador ainda não faz (só o programa instalado no computador).
ErroNucleo indisponivelNoNavegador(String oque) => ErroNucleo(
  'IndisponivelNoNavegador',
  '$oque ainda não está disponível no Baiacu pelo navegador. Use o programa instalado no computador.',
);

/// O erro de verdade por trás de um `.wait` de record que falhou. O Dart embrulha os erros em
/// [ParallelWaitError] e a mensagem do núcleo some: no Modo Cliente, a tela de acesso mostrava
/// "falha ao abrir o Baiacu" no lugar de "Serviço Baiacu NFSe - Dados indisponível". Prefere o
/// erro do núcleo; sem ele, o primeiro erro; fora de um `.wait`, o próprio [erro].
Object desembrulhar(Object erro) {
  if (erro is! ParallelWaitError) return erro;
  final erros = switch (erro.errors) {
    (final Object? a, final Object? b) => [a, b],
    (final Object? a, final Object? b, final Object? c) => [a, b, c],
    (final Object? a, final Object? b, final Object? c, final Object? d) => [
      a,
      b,
      c,
      d,
    ],
    (
      final Object? a,
      final Object? b,
      final Object? c,
      final Object? d,
      final Object? e,
    ) =>
      [a, b, c, d, e],
    (
      final Object? a,
      final Object? b,
      final Object? c,
      final Object? d,
      final Object? e,
      final Object? f,
    ) =>
      [a, b, c, d, e, f],
    final List<Object?> lista => lista,
    _ => const <Object?>[],
  };
  final falhas = [
    for (final e in erros)
      if (e is AsyncError) e.error,
  ];
  return falhas.whereType<ErroNucleo>().firstOrNull ?? falhas.firstOrNull ?? erro;
}

extension SemEmbrulho<T> on Future<T> {
  /// Para o `.wait` de um record: se alguma chamada falhar, lança o erro dela
  /// ([desembrulhar]), não o [ParallelWaitError].
  Future<T> get semEmbrulho => catchError(
    (Object erro, StackTrace pilha) =>
        Error.throwWithStackTrace(desembrulhar(erro), pilha),
  );
}

class _Pendente {
  _Pendente(this.aoAvisar);
  final void Function(Object?)? aoAvisar;
  final Completer<Object?> resultado = Completer<Object?>();
}

/// Uma chamada pode produzir vários avisos antes da única resposta final.
class CanalNucleo {
  final Map<int, _Pendente> _pendentes = {};

  Future<T> preparar<T>(int id, {void Function(Object?)? aoAvisar}) {
    if (_pendentes.containsKey(id)) throw StateError('Chamada duplicada: $id');
    final p = _Pendente(aoAvisar);
    _pendentes[id] = p;
    return p.resultado.future.then((valor) => valor as T);
  }

  void responder(int id, Map<String, dynamic> resposta) {
    final p = _pendentes[id];
    if (p == null) return;
    if (resposta.containsKey('aviso')) {
      p.aoAvisar?.call(resposta['aviso']);
      return;
    }
    _pendentes.remove(id);
    try {
      p.resultado.complete(abrir(resposta));
    } catch (erro, pilha) {
      p.resultado.completeError(erro, pilha);
    }
  }

  void falhar(int id, Object erro, StackTrace pilha) {
    _pendentes.remove(id)?.resultado.completeError(erro, pilha);
  }

  static Object? abrir(Map<String, dynamic> resposta) {
    final erro = resposta['erro'];
    if (erro is Map<String, dynamic>) {
      throw ErroNucleo(
        erro['tipo'] as String? ?? 'RuntimeError',
        erro['msg'] as String? ?? '',
        erro['dados'],
      );
    }
    if (!resposta.containsKey('ok')) {
      throw const FormatException('Resposta do núcleo sem resultado.');
    }
    return resposta['ok'];
  }
}
