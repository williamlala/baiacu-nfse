/// A lista "Cliente" em que se busca digitando (Emitir e Pagamentos › Gerenciar clientes): inteira quando é
/// pequena; quando é grande, só uma parte vai para o menu, escolhida pelo que a pessoa digita.
library;

import '../kit/flet.dart';
import '../kit/formatos.dart';

/// (documento, texto exibido, texto da busca).
typedef ClienteDaLista = (String, String, String);

/// Quantos clientes o menu mostra de uma vez.
const maximoDeClientes = 200;

ClienteDaLista clienteDaLista(String documento, String exibido) =>
    (documento, exibido, buscaCompacta(exibido));

/// Refaz as opções da [lista] com os [todos] que casam com [termo], os que começam com ele primeiro.
void filtrarClientes(Suspensa lista, List<ClienteDaLista> todos, String termo) {
  final termos = termosBusca(termo);
  final compacto = termos.join();
  List<ClienteDaLista> achou;
  if (todos.length <= maximoDeClientes || compacto.isEmpty) {
    achou = todos;
  } else {
    final comeca = [
      for (final p in todos)
        if (p.$3.startsWith(compacto)) p,
    ];
    final contem = [
      for (final p in todos)
        if (termos.every(p.$3.contains) && !p.$3.startsWith(compacto)) p,
    ];
    achou = [...comeca, ...contem];
  }
  var recorte = achou.take(maximoDeClientes).toList();
  // A opção SELECIONADA nunca sai da janela (sem ela o campo perderia o rótulo).
  final sel = lista.valor;
  if (sel != null && recorte.every((p) => p.$1 != sel)) {
    for (final p in todos) {
      if (p.$1 == sel) {
        recorte = [p, ...recorte.take(maximoDeClientes - 1)];
        break;
      }
    }
  }
  final atuais = lista.opcoes;
  if (atuais.length == recorte.length) {
    var igual = true;
    for (var i = 0; i < atuais.length; i++) {
      if (atuais[i].chave != recorte[i].$1 || atuais[i].texto != recorte[i].$2) {
        igual = false;
        break;
      }
    }
    if (igual) return;
  }
  lista.opcoes = [for (final p in recorte) Opcao(p.$1, p.$2)];
}

/// A pessoa digitou no campo.
void digitouCliente(Suspensa lista, List<ClienteDaLista> todos, String texto) {
  // Só age com lista GRANDE (janela nossa); pequenas ficam com o filtro do próprio menu.
  if (todos.length <= maximoDeClientes) return;
  // As setas do teclado escrevem no campo o item realçado: isso não é uma busca nova, e trocar
  // as opções fecharia o menu no meio da escolha.
  if (lista.opcoes.any((o) => o.texto == texto)) return;
  filtrarClientes(lista, todos, texto);
  lista.avisar();
}
