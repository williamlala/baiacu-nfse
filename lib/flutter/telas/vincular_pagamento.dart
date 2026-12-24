/// Vincular pagamento (tela Emitir): o que o cliente já pagou por esta nota (aba Recebidos) e quando ele
/// paga o resto (aba Agendados). A soma das duas tem de fechar com o valor da nota. Tudo é só desta nota e
/// entra na conta de pagamento do serviço dela. Opcional.
///
/// Nada vai para a NFS-e: o vínculo é interno (módulo Pagamentos). O núcleo (no Modo Cliente e no navegador,
/// o do servidor) confere tudo de novo antes de emitir, reserva o crédito e grava depois da nota autorizada
/// ou em contingência (`pagamentos.rs`).
library;

import 'dart:async';

import 'package:flutter/material.dart';

import '../app/app.dart';
import '../kit/flet.dart';
import '../kit/formatos.dart';
import 'pagamentos_da_nota.dart';
import 'pagamentos_dados.dart';

/// O que o cliente já pagou.
class PagamentoVinculado {
  const PagamentoVinculado({
    required this.data,
    required this.forma,
    required this.valor,
    this.idTransacao = '',
  });

  /// AAAA-MM-DD
  final String data;
  final String forma;

  /// Centavos.
  final int valor;
  final String idTransacao;

  Map<String, Object?> paraNucleo() => {
    'data': data,
    'forma': forma,
    'valor': valor,
    'id_transacao': idTransacao,
  };
}

/// O que ele ainda vai pagar, e quando.
class AgendamentoVinculado {
  const AgendamentoVinculado({required this.valor, required this.vencimento, this.observacao = ''});

  /// Centavos.
  final int valor;

  /// AAAA-MM-DD
  final String vencimento;
  final String observacao;

  Map<String, Object?> paraNucleo() => {
    'valor': valor,
    'vencimento': vencimento,
    'observacao': observacao,
  };
}

/// O vínculo escolhido na tela Emitir (vai em `pagamentos` do `emissao.emitir`).
class VinculoPagamento {
  const VinculoPagamento({
    required this.conta,
    required this.valor,
    this.pagamentos = const [],
    this.agendamentos = const [],
  });

  /// O nome da conta de pagamento do serviço, para mostrar.
  final String conta;

  /// O valor da nota com que a conta fechou, em centavos.
  final int valor;
  final List<PagamentoVinculado> pagamentos;
  final List<AgendamentoVinculado> agendamentos;

  int get recebido => pagamentos.fold(0, (a, p) => a + p.valor);
  int get agendado => agendamentos.fold(0, (a, p) => a + p.valor);

  /// Quanto desta nota sai do crédito de cliente.
  int get doCredito => pagamentos.fold(0, (a, p) => a + (p.forma == tipoCredito ? p.valor : 0));

  /// "R$ 50,00 recebidos (R$ 20,00 com crédito de cliente) e R$ 2.070,00 agendados".
  String get resumo => [
    if (recebido > 0 || agendado == 0)
      '${reais(recebido)} recebidos'
          '${doCredito > 0 ? ' (${reais(doCredito)} com crédito de cliente)' : ''}',
    if (agendado > 0) '${reais(agendado)} agendados',
  ].join(' e ');

  /// [competencia]: AAAA-MM.
  Map<String, Object?> paraNucleo({
    required String servicoNome,
    required String tomadorNome,
    required String competencia,
  }) => {
    'servico_nome': servicoNome,
    'tomador_nome': tomadorNome,
    'competencia': competencia,
    'valor': valor,
    'pagamentos': [for (final p in pagamentos) p.paraNucleo()],
    'agendamentos': [for (final a in agendamentos) a.paraNucleo()],
  };
}

/// Abre a janela. [valorNota]: o que o cliente deve pagar pela nota, em centavos (estimado). [ibsCbs]: a
/// parte do IBS e da CBS nesse valor, quando somam por fora (de 01/03/2027 em diante); [semIbsCbs]: por que
/// eles ficaram fora da estimativa. [issDescontado]: o ISS retido que já saiu do valor; [issRetido]: há
/// retenção, mas sem a alíquota do município ela ainda não saiu. [vencimentoSugerido] (AAAA-MM-DD): o
/// vencimento original da locação, quando houver. [atual]: o vínculo que a pessoa reabre; tirado tudo dele,
/// Salvar o desfaz ([aoConcluir] recebe `null`).
void abrirVincularPagamento(
  App app, {
  required String prestador,
  required String tomador,
  required String tomadorNome,
  required String servico,
  required String servicoNome,
  required int valorNota,
  required bool homologacao,
  required ValueChanged<VinculoPagamento?> aoConcluir,
  bool issRetido = false,
  int issDescontado = 0,
  int ibsCbs = 0,
  String semIbsCbs = '',
  String vencimentoSugerido = '',
  VinculoPagamento? atual,
}) {
  late final Dialogo d;
  late final EditorDePagamentos editor;
  late final FocusNode focoSalvar;
  var carregando = true;
  String? erroConta;
  int? conta;
  var nomeDaConta = '';

  /// O que está (ou falta) no valor estimado da nota: a linha do cartão e a explicação na dica.
  final (String, String?) composicao = semIbsCbs.isNotEmpty
      ? (
          'Estimado, sem o IBS e a CBS',
          '$semIbsCbs O IBS e a CBS somam ao valor da nota: a diferença entra no último agendamento '
              'quando a nota for autorizada.',
        )
      : ibsCbs > 0
      ? (
          'Com ${reais(ibsCbs)} de IBS e CBS${issRetido ? ', antes do ISS' : ''}',
          'Estimado: ${reais(valorNota - ibsCbs)} do serviço mais ${reais(ibsCbs)} de IBS e CBS, que '
              'somam ao valor da nota.${issRetido ? ' O ISS retido ainda será descontado.' : ''}',
        )
      : issDescontado > 0
      ? ('Líquido, sem ${reais(issDescontado)} de ISS retido', null)
      : issRetido
      ? (
          'Estimado, antes do ISS retido',
          'O município não informou a alíquota: o ISS retido sai do último agendamento quando a nota '
              'for autorizada.',
        )
      : ('Valor líquido estimado', null);

  bool semNada() =>
      atual != null && editor.recebidos.linhas.isEmpty && editor.agendados.linhas.isEmpty;

  void fechar(VinculoPagamento? vinculo) {
    app.fecharEsta(d);
    aoConcluir(vinculo);
  }

  void salvar() {
    if (carregando) return;
    if (semNada()) {
      registrar('Vincular pagamento: vínculo desfeito, sem nenhum pagamento.');
      return fechar(null);
    }
    final problema = erroConta ?? editor.problema;
    if (problema != null) {
      app.toast(problema, erro: true);
      return editor.mostrarAberta();
    }
    final v = VinculoPagamento(
      conta: nomeDaConta,
      valor: valorNota,
      pagamentos: [
        for (final l in editor.recebidos.linhas)
          PagamentoVinculado(
            data: l.dataEmIso,
            forma: l.codigoDaForma,
            valor: l.centavos,
            idTransacao: l.texto.text.trim(),
          ),
      ],
      agendamentos: [
        for (final l in editor.agendados.linhas)
          AgendamentoVinculado(
            valor: l.centavos,
            vencimento: l.dataEmIso,
            observacao: l.texto.text.trim(),
          ),
      ],
    );
    registrar(
      'Vincular pagamento: ${v.pagamentos.length} recebido(s) e ${v.agendamentos.length} '
      'agendamento(s), ${v.resumo}, na conta ${conta ?? 'nova'}.',
    );
    fechar(v);
  }

  d = Dialogo(
    // O ambiente da nota: é nele que o valor vai contar em Pagamentos.
    titulo: (_) =>
        tituloDePagamentos(app, 'Vincular pagamento${homologacao ? ' (homologação)' : ''}'),
    largura: TamanhosVincularPagamento.janela.largura,
    conteudo: (context) {
      final nova = conta == null && nomeDaConta.isNotEmpty;
      final daConta = nomeDaConta.isEmpty ? '…' : '$nomeDaConta${nova ? ' (nova)' : ''}';
      return editor.conteudo(
        context,
        rodape: composicao.$1,
        dica: composicao.$2,
        situa: 'Cliente: $tomadorNome  •  Serviço: $servicoNome  •  Conta de pagamento: $daConta',
        situaPorExtenso:
            'Cliente: $tomadorNome\nServiço: $servicoNome\nConta de pagamento: $nomeDaConta'
            '${nova ? ' (será criada com a emissão da nota)' : ''}',
      );
    },
    acoes: (_) => acoesDePagamentos(
      aoCancelar: () => app.fecharEsta(d),
      aoSalvar: salvar,
      focoSalvar: focoSalvar,
      ocupada: carregando,
    ),
    idLayout: 'Janela.vincularPagamento',
  );

  /// Lê a conta do serviço e o crédito que o cliente tem.
  Future<void> ler() async {
    try {
      final r = await chamar<Map>('pagamentos.conta_da_nota', {
        'prestador': prestador,
        'tomador': tomador,
        'tomador_nome': tomadorNome,
        'servico': servico,
        'servico_nome': servicoNome,
        'homologacao': homologacao,
      });
      if (!d.aberto) return;
      final c = r['conta'] as Map;
      conta = (c['id'] as num?)?.toInt();
      nomeDaConta = '${c['nome']}';
      editor.creditoDoCliente = (r['credito'] as num?)?.toInt() ?? 0;
      registrar(
        'Vincular pagamento: janela aberta (${atual == null ? 'vínculo novo' : 'reabrindo o vínculo'}), '
        'conta ${conta ?? 'nova'}, crédito ${reais(editor.creditoDoCliente)}.',
      );
      app.focar(editor.recebidos.focoIncluir);
    } catch (e) {
      if (!d.aberto) return;
      erroConta = 'Não foi possível ler a conta de pagamento: ${e is ErroNucleo ? e.msg : e}';
      app.toast(erroConta!, erro: true);
    }
    carregando = false;
    editor.parado = erroConta != null;
    d.atualizar();
  }

  focoSalvar = d.foco();
  editor = EditorDePagamentos(
    app,
    d,
    valorNota: valorNota,
    vencimentoSugerido: vencimentoSugerido,
    aoFechar: () => app.focar(focoSalvar),
  )..parado = true;
  for (final p in atual?.pagamentos ?? const <PagamentoVinculado>[]) {
    editor.recebidos.linhas.add(
      LinhaPagamento(
        d,
        forma: p.forma,
        valor: p.valor,
        data: dataIsoParaBr(p.data),
        texto: p.idTransacao,
        confirmada: true,
      ),
    );
  }
  for (final a in atual?.agendamentos ?? const <AgendamentoVinculado>[]) {
    editor.agendados.linhas.add(
      LinhaPagamento(
        d,
        valor: a.valor,
        data: dataIsoParaBr(a.vencimento),
        texto: a.observacao,
        confirmada: true,
      ),
    );
  }
  app.mostrarDialogo(d);
  unawaited(ler());
}
