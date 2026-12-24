/// ÍCONES de papel fixo: o mesmo objeto usa sempre o mesmo desenho, em qualquer tela (regra do
/// usuário, 18/12/2026). Antes de escolher um ícone para um campo de data, um lápis de edição ou
/// outro papel listado aqui, use a constante; um papel novo que se repete entra aqui.
///
/// Em 18/12/2026 o campo "Vencimento original" da locação usava `calendar_month` (cheio) e o do
/// Emitir `event_available_outlined`, enquanto a "Data de competência" usava
/// `calendar_month_outlined`: três desenhos para o mesmo botão.
library;

import 'package:flutter/material.dart' show Icons, IconData;

abstract final class Icones {
  /// Botão que abre o calendário de um campo de data (competência, emissão, vencimento,
  /// períodos, pagamentos).
  static const IconData calendario = Icons.calendar_month_outlined;

  /// Lápis: editar ou renomear um item (cliente, lote, unidade, conta, grupo) e o botão
  /// "Editar" que libera um formulário travado. Contornado, como o calendário ao lado dele.
  static const IconData editar = Icons.edit_outlined;

  /// Lixeira: excluir um item (unidade, parcela, pagamento, conta).
  static const IconData excluir = Icons.delete_outline;

  /// Confirmar um item de uma lista ou concluir uma janela (Vincular, Registrar, Lançar).
  static const IconData confirmar = Icons.check;

  /// Incluir mais um item (pagamento, parcela, unidade, conta).
  static const IconData incluir = Icons.add;

  /// O crédito de cliente: o que ele pagou antecipado.
  static const IconData credito = Icons.savings_outlined;

  /// O pagamento que já entrou (aba Recebidos) e "Dar baixa", que leva um agendado para lá.
  static const IconData recebido = Icons.price_check;

  /// O pagamento com data para entrar (aba Agendados).
  static const IconData agendado = Icons.event_outlined;

  /// O histórico: quem fez o quê, e quando.
  static const IconData historico = Icons.history;

  /// Explicação do assunto da tela ("Como funciona").
  static const IconData ajuda = Icons.help_outline;

  /// Validade de certificado (vencido ou a data de validade).
  static const IconData validade = Icons.event_busy;

  /// Data e hora do computador (aviso de relógio errado).
  static const IconData hora = Icons.schedule;
}
