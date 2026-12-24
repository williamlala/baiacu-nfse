/// "Como funciona" do módulo Pagamentos: as contas, a baixa, a edição, o crédito, as pendências, o histórico
/// e o "Vincular pagamento" do Emitir. Aberto pela tela Pagamentos e pelas janelas de pagamentos.
library;

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../kit/flet.dart';

const _assuntos = <(String, IconData, String, String)>[
  (
    'servico',
    Icons.account_balance_wallet_outlined,
    'Conta do serviço',
    'Cada serviço cadastrado para um cliente ganha a sua conta sozinho, mesmo zerada. As notas emitidas com '
        '"Vincular pagamento" entram nela, um registro por NFS-e. Nela não se lança nada à mão.',
  ),
  (
    'vincular',
    Icons.link,
    'Vincular pagamento, ao emitir a nota',
    'Em Recebidos, diga o que o cliente já pagou; em Agendados, quando ele paga o resto. Os dois descontam do '
        'saldo restante, que tem de chegar a zero, e um não muda o outro sozinho. Só é gravado quando a nota é '
        'autorizada ou fica em contingência.',
  ),
  (
    'corrigir',
    Icons.payments_outlined,
    'Gerenciar pagamentos',
    'No "..." da NFS-e ou do lançamento: mostra tudo o que está recebido e agendado. Dá para mudar forma, '
        'valor e data, marcar outro vencimento, incluir, dar baixa ou excluir. Nada muda antes de Salvar.',
  ),
  (
    'pagamento',
    Icones.recebido,
    'Dar baixa',
    'Na aba Agendados de Gerenciar pagamentos: o cliente pagou, e você informa quanto, como e quando. Se foi '
        'só uma parte, o resto continua agendado para o mesmo vencimento.',
  ),
  (
    'controle',
    Icons.manage_accounts_outlined,
    'Gerenciar clientes',
    'Busque um cliente para ver tudo o que ele tem, cuidar do crédito dele ou criar uma conta de controle (em '
        'laranja), para o que não vem de nota, como um acordo ou um empréstimo. Nela, o valor do lançamento é '
        'o que está recebido mais o agendado.',
  ),
  (
    'credito',
    Icones.credito,
    'Crédito de cliente',
    'O que ele pagou antecipado. É um valor só, fora das contas: em Gerenciar crédito você inclui, desconta '
        'e vê o histórico. Para usar, escolha a forma "Crédito de cliente" ao vincular ou dar baixa. O valor '
        'da nota não muda.',
  ),
  (
    'pendencias',
    Icons.pending_actions_outlined,
    'PENDÊNCIAS: a nota foi cancelada',
    'Os pagamentos de uma nota cancelada (ou de um envio que não saiu) esperam no começo da lista. Você '
        'decide: usar em outra nota, deixar como crédito, marcar como devolvido ou manter a cobrança.',
  ),
  (
    'historico',
    Icones.historico,
    'Histórico',
    'Na janela da conta e em Gerenciar clientes: quem lançou, alterou, deu baixa ou cancelou, e quando.',
  ),
  (
    'ambiente',
    Icons.science_outlined,
    'Produção e homologação',
    'As contas são as mesmas nos dois. O pagamento de uma nota conta apenas no ambiente em que ela foi '
        'emitida. Escolha qual ver no filtro Ambiente.',
  ),
  (
    'interno',
    Icons.lock_outline,
    'Por enquanto, só para o seu controle',
    'O pagamento ainda não sai na NFS-e: falta o layout oficial para isso. Nada do que está aqui vai para a '
        'Receita, e o cliente não vê.',
  ),
];

void abrirComoFuncionaPagamentos(App app) {
  late final Dialogo d;
  d = Dialogo(
    titulo: (_) => app.tituloComX(
      lin(
        [
          const Ico(Icones.ajuda, idLayout: 'Pagamentos.ajuda.icone'),
          textoTitulo('Como funciona'),
        ],
        idLayout: 'Grupo.pagamentos.ajuda.titulo',
      ),
    ),
    largura: TamanhosPagamentos.janelaAjuda.largura,
    conteudo: (context) {
      final cores = Theme.of(context).colorScheme;
      return col(
        [
          for (final (id, icone, titulo, texto) in _assuntos)
            lin(
              [
                Ct(
                  largura: 34,
                  altura: 34,
                  alinhar: Alignment.center,
                  cor: cores.primary.withValues(alpha: .12),
                  raio: BorderRadius.circular(9),
                  child: Ico(
                    icone,
                    cor: cores.primary,
                    tamanho: 19,
                    idLayout: 'Pagamentos.ajuda.$id.icone',
                  ),
                ),
                Expanded(
                  child: col(
                    [
                      Tx(titulo, peso: FontWeight.w600, idLayout: 'Pagamentos.ajuda.$id.titulo'),
                      Tx(
                        texto,
                        cor: cores.onSurfaceVariant,
                        idLayout: 'Pagamentos.ajuda.$id.texto',
                      ),
                    ],
                    espaco: 2,
                    justa: true,
                    idLayout: 'Grupo.pagamentos.ajuda.$id.textos',
                  ),
                ),
              ],
              cruzado: CrossAxisAlignment.start,
              idLayout: 'Grupo.pagamentos.ajuda.$id',
            ),
        ],
        espaco: 14,
        justa: true,
        idLayout: 'Grupo.pagamentos.ajuda',
      );
    },
    acoes: (_) => [
      Botao(
        'Entendi',
        aoClicar: () => app.fecharEsta(d),
        idLayout: 'Pagamentos.ajuda.fechar',
      ),
    ],
    idLayout: 'Janela.pagamentos.ajuda',
  );
  app.mostrarDialogo(d);
}
