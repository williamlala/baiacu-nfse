/// As contas a receber na memória da tela. Cada serviço do cadastro de um cliente tem a sua conta de
/// pagamento, com um registro por NFS-e; as outras são contas de controle, que a pessoa cria e onde ela
/// lança saldo devedor. O crédito de cliente fica à parte: um valor só por cliente, com o histórico dele. As
/// notas que perderam o efeito também ficam fora das contas, nas pendências do cliente. Vem tudo de
/// `pagamentos.listar`; aqui só se soma, agrupa, filtra e ordena.
library;

import 'dart:math' as math;

import 'package:flutter/material.dart' show IconData, Icons;

import '../icones.dart';
import '../kit/formatos.dart';

int _int(Object? v) => (v as num?)?.toInt() ?? 0;
String _txt(Object? v) => (v as String?) ?? '';

/// Centavos -> "R$ 1.500,00".
String reais(int centavos) => centavos < 0
    ? '-${brlDigitos('${-centavos}')}'
    : brlDigitos('$centavos');

/// O código da forma de pagamento "Crédito de cliente".
const tipoCredito = 'credito';

/// A forma do que se desconta do crédito sem devolver nada ao cliente: não é uma forma de pagamento.
const formaAjuste = ('ajuste', 'Ajuste', Icons.tune);

/// Formas de pagamento: as mesmas do núcleo (`pagamentos.rs`, `FORMAS`).
const formasPagamento = <(String, String, IconData)>[
  (tipoCredito, 'Crédito de cliente', Icones.credito),
  ('pix', 'Pix', Icons.pix),
  ('dinheiro', 'Dinheiro', Icons.payments_outlined),
  ('boleto', 'Boleto', Icons.receipt_outlined),
  ('cartao_credito', 'Cartão de crédito', Icons.credit_card),
  ('cartao_debito', 'Cartão de débito', Icons.credit_card_outlined),
  ('transferencia', 'Transferência', Icons.account_balance_outlined),
  ('cheque', 'Cheque', Icons.money),
  ('outro', 'Outro', Icons.more_horiz),
];

(String, String, IconData) _forma(String codigo) => switch (codigo) {
  // 'baixa': como o que se tirava do crédito ficava gravado até 23/12/2026.
  'ajuste' || 'baixa' => formaAjuste,
  _ => formasPagamento.firstWhere(
    (f) => f.$1 == codigo,
    orElse: () => (codigo, codigo, Icons.payments_outlined),
  ),
};
String rotuloForma(String codigo) => _forma(codigo).$2;
IconData iconeForma(String codigo) => _forma(codigo).$3;

/// O que identifica um cliente em Pagamentos: o documento ou, sem ele, o nome.
String chaveDoCliente(String documento, String nome) => documento.isEmpty ? 'nome:$nome' : documento;

/// Um lançamento como o núcleo guarda: uma parcela de uma nota ou o que foi lançado à mão. Valores em
/// centavos, datas em AAAA-MM-DD.
class LancamentoConta {
  LancamentoConta(Map<Object?, Object?> m)
    : id = _int(m['id']),
      registro = _int(m['registro_id'] ?? m['id']),
      conta = _int(m['conta']),
      descricao = _txt(m['descricao']),
      referencia = _txt(m['referencia']),
      valor = _int(m['valor']),
      recebido = _int(m['recebido']),
      saldo = _int(m['saldo']),
      vencimento = _txt(m['vencimento']),
      parcela = _int(m['parcela']),
      parcelas = _int(m['parcelas']),
      notaChave = _txt(m['nota_chave']),
      notaNumero = _txt(m['nota_numero']),
      observacao = _txt(m['observacao']),
      motivoCancelamento = _txt(m['motivo_cancelamento']),
      situacao = _txt(m['situacao']),
      ambiente = _txt(m['ambiente']),
      pendencia = _txt(m['pendencia']),
      pendenciaTitulo = _txt(m['pendencia_titulo']),
      alteradoEm = _txt(m['alterado_em']),
      pagamentos = _int(m['pagamentos']);

  final int id, conta, valor, recebido, saldo, parcela, parcelas, pagamentos;

  /// De que lançamento feito à mão ele é uma parte: o id do primeiro (o dele mesmo, se é o único).
  final int registro;

  /// AAAA-MM: a competência da nota ou o mês do vencimento.
  final String referencia;

  /// O nome do que foi lançado à mão.
  final String descricao;
  final String vencimento, notaChave, notaNumero, observacao, motivoCancelamento;

  /// A última mudança ('' = nenhuma): vai junto com a edição, para o núcleo saber se a tela viu a de agora.
  final String alteradoEm;

  /// aberta | vencida | quitada | cancelada | pendencia
  final String situacao;

  /// O ambiente da nota vinculada ('1' produção, '2' homologação). Sem nota, em branco: o lançamento
  /// vale nos dois.
  final String ambiente;

  /// Por que a nota perdeu o efeito ('' = não perdeu) e o texto pronto ("NFS-e nº 118, cancelada em…").
  final String pendencia, pendenciaTitulo;

  /// Quanto do recebido foi pago com o crédito do cliente.
  int doCredito = 0;

  /// Em que ambiente ele gasta crédito do cliente: o da nota ou, sem nota, o de produção (como o núcleo).
  String get ambienteDoCredito => ambiente == '2' ? '2' : '1';

  bool valeEm(String outro) => ambiente.isEmpty || ambiente == outro;
  bool get cancelado => situacao == 'cancelada';
  bool get temNota => notaChave.isNotEmpty;
}

/// A soma dos lançamentos de uma conta ou de um registro (todos ou só os de um período de vencimento).
class ResumoConta {
  ResumoConta(Iterable<LancamentoConta> lancamentos) {
    var quitados = 0;
    String? aberto, ultimo, cancelado;
    for (final m in lancamentos) {
      recebido += m.recebido;
      if (m.cancelado) {
        cancelado ??= m.vencimento;
        continue;
      }
      if (m.saldo > 0) {
        saldo += m.saldo;
        abertos++;
        if (aberto == null || m.vencimento.compareTo(aberto) < 0) aberto = m.vencimento;
        if (m.situacao == 'vencida') {
          vencido += m.saldo;
          vencidos++;
        }
      } else {
        quitados++;
      }
      if (ultimo == null || m.vencimento.compareTo(ultimo) > 0) ultimo = m.vencimento;
    }
    situacao = vencidos > 0
        ? 'vencida'
        : abertos > 0
        ? 'aberta'
        : quitados > 0
        ? 'quitada'
        : lancamentos.isNotEmpty
        ? 'cancelada'
        : 'vazia';
    vencimento = aberto ?? ultimo ?? (situacao == 'cancelada' ? cancelado : null) ?? '';
  }

  /// O que foi pago, em dinheiro ou com o crédito do cliente.
  int recebido = 0;
  int saldo = 0, vencido = 0, abertos = 0, vencidos = 0;

  /// O vencimento mais antigo em aberto; sem nada em aberto, o último. O de um cancelado só aparece
  /// quando tudo está cancelado.
  late final String vencimento;

  /// vencida | aberta | vazia (nada lançado ainda) | quitada | cancelada
  late final String situacao;

  /// "Vencida", "3 vencidos", "Em aberto"…
  String get rotulo => switch (situacao) {
    'vencida' => vencidos == 1 ? 'Vencida' : '$vencidos vencidos',
    'aberta' => 'Em aberto',
    'quitada' => 'Quitada',
    'vazia' => 'Zerada',
    _ => 'Cancelada',
  };

  /// Ordem natural da lista: o que pede atenção vem primeiro.
  int get ordem => const [
    'vencida',
    'aberta',
    'quitada',
    'vazia',
    'cancelada',
  ].indexOf(situacao);
}

/// Um registro da conta, como a janela mostra: uma NFS-e ou um lançamento feito à mão, com as parcelas
/// dele (uma por vencimento).
class RegistroConta {
  RegistroConta(this.partes);

  /// As parcelas, do vencimento mais antigo ao mais novo.
  final List<LancamentoConta> partes;
  LancamentoConta get primeiro => partes.first;

  late final resumo = ResumoConta(partes);
  String get vencimento => resumo.vencimento;

  String get chave => _chaveDoRegistro(primeiro);
  static String _chaveDoRegistro(LancamentoConta m) => m.temNota ? m.notaChave : 'm${m.registro}';
  bool get temNota => primeiro.temNota;

  /// Ainda sem NFS-e: a DPS está em contingência.
  bool get emContingencia => primeiro.notaChave.startsWith('fila:');
  bool get cancelado => partes.every((m) => m.cancelado);

  int get recebido => resumo.recebido;
  int get doCredito => partes.fold(0, (a, m) => a + m.doCredito);

  /// A soma das parcelas (sem as canceladas, se só algumas foram).
  int get valor => partes.fold(0, (a, m) => a + (m.cancelado && !cancelado ? 0 : m.valor));

  /// O nome do registro na lista: o número da nota ou o nome do lançamento.
  String get titulo => temNota
      ? emContingencia
            ? 'DPS ${primeiro.notaNumero}'
            : primeiro.notaNumero
      : primeiro.descricao;

  /// Como as mensagens se referem a ele: 'NFS-e nº 118' ou '"Acordo"'.
  String get nome => temNota
      ? '${emContingencia ? 'DPS' : 'NFS-e'} nº ${primeiro.notaNumero}'
      : '"${primeiro.descricao}"';

  /// "Parcela 2/3".
  String parcela(LancamentoConta m) => 'Parcela ${partes.indexOf(m) + 1}/${partes.length}';

  /// "Competência: 12/2026  ·  3 parcelas", "Saldo devedor  ·  mensal 2/12"…
  String get apoio => [
    if (temNota) ...[
      if (emContingencia) 'Em contingência',
      if (primeiro.referencia.length == 7)
        'Competência: ${primeiro.referencia.substring(5)}/${primeiro.referencia.substring(0, 4)}',
      if (partes.length > 1) '${partes.length} parcelas',
      if (doCredito > 0) 'crédito: ${reais(doCredito)}',
    ] else ...[
      'Saldo devedor',
      if (primeiro.parcelas > 1) 'mensal ${primeiro.parcela}/${primeiro.parcelas}',
      if (partes.length > 1) '${partes.length} parcelas',
    ],
  ].join('  ·  ');

  /// vencida | aberta | quitada | cancelada
  String get situacao => resumo.situacao;

  String get rotulo => rotuloDaSituacao(situacao);
}

/// A situação de um registro ou de uma parcela, para o selo.
String rotuloDaSituacao(String situacao) => switch (situacao) {
  'vencida' => 'Vencido',
  'quitada' => 'Quitado',
  'cancelada' => 'Cancelado',
  _ => 'Em aberto',
};

/// A conta de pagamento de um cliente: a de um serviço dele ou uma de controle. É a mesma em produção e em
/// homologação: só o lançamento com nota vinculada fica no ambiente dela.
class ContaPagamento {
  ContaPagamento(Map<Object?, Object?> c, List<LancamentoConta> lancamentos)
    : this._(
        id: _int(c['id']),
        tomador: _txt(c['tomador']),
        cliente: _txt(c['tomador_nome']),
        servico: _txt(c['servico']),
        servicoNome: _txt(c['servico_nome']),
        nome: _txt(c['nome']),
        lancamentos: [for (final m in lancamentos) if (m.pendencia.isEmpty) m],
        pendentes: [for (final m in lancamentos) if (m.pendencia.isNotEmpty) m],
      );

  ContaPagamento._({
    required this.id,
    required this.tomador,
    required this.cliente,
    required this.servico,
    required this.servicoNome,
    required this.nome,
    required this.lancamentos,
    required this.pendentes,
    ContaPagamento? inteira,
  }) : _inteira = inteira;

  final int id;
  final String tomador, cliente, nome;

  /// O serviço de que a conta nasceu (o nome em branco: conta de controle) e o código dele no cadastro (em
  /// branco se ele não está mais lá).
  final String servico, servicoNome;

  /// Conta de serviço: o que entra nela vem das notas emitidas, nunca de lançamento à mão.
  bool get deServico => servicoNome.isNotEmpty;

  /// O que as janelas escrevem embaixo do nome de uma conta de controle, em laranja como ele.
  static const deControle = 'Conta de controle';
  final List<LancamentoConta> lancamentos;

  /// Os das notas que perderam o efeito: não contam na conta, ficam nas pendências do cliente.
  final List<LancamentoConta> pendentes;
  final ContaPagamento? _inteira;

  // A soma, a pesquisa e os registros só são montados quando alguém os usa (a conta é refeita a cada
  // troca de ambiente).
  late final resumo = ResumoConta(lancamentos);
  late final busca = TextoDeBusca(
    '$cliente $tomador $nome $servicoNome '
    '${lancamentos.map((m) => '${m.notaNumero} ${m.descricao}').join(' ')}',
  );

  /// Um registro por NFS-e e um por lançamento feito à mão: em aberto (do vencimento mais antigo ao mais
  /// novo), recebidos e cancelados (do mais novo ao mais antigo).
  late final List<RegistroConta> registros = () {
    final porRegistro = <String, List<LancamentoConta>>{};
    for (final m in lancamentos) {
      (porRegistro[RegistroConta._chaveDoRegistro(m)] ??= []).add(m);
    }
    final todos = [
      for (final partes in porRegistro.values)
        RegistroConta(
          partes..sort((a, b) {
            final v = a.vencimento.compareTo(b.vencimento);
            return v != 0 ? v : a.id.compareTo(b.id);
          }),
        ),
    ];
    int grupo(RegistroConta r) => switch (r.situacao) {
      'vencida' || 'aberta' => 0,
      'cancelada' => 2,
      _ => 1,
    };
    return todos..sort((a, b) {
      final g = grupo(a).compareTo(grupo(b));
      if (g != 0) return g;
      final v = a.vencimento.compareTo(b.vencimento);
      if (v != 0) return grupo(a) == 0 ? v : -v;
      return b.primeiro.id.compareTo(a.primeiro.id);
    });
  }();

  /// A conta com todos os lançamentos, inclusive os que o filtro Ambiente deixou de fora.
  ContaPagamento get inteira => _inteira ?? this;

  /// A conta como o filtro Ambiente mostra: sai só o lançamento com nota emitida no outro ambiente.
  ContaPagamento noAmbiente(String ambiente) => ContaPagamento._(
    id: id,
    tomador: tomador,
    cliente: cliente,
    servico: servico,
    servicoNome: servicoNome,
    nome: nome,
    lancamentos: [for (final m in lancamentos) if (m.valeEm(ambiente)) m],
    pendentes: [for (final m in pendentes) if (m.valeEm(ambiente)) m],
    inteira: this,
  );

}

/// O que `pagamentos.listar` devolve, pronto para a tela: as contas, cada uma com os seus lançamentos, e o
/// crédito de cada cliente que já teve algum ([chaveDoCliente]).
({List<ContaPagamento> contas, Map<String, CreditoDeCliente> creditos}) lerPagamentos(
  Map<Object?, Object?> r,
) {
  final creditos = <String, CreditoDeCliente>{};
  final guardas = <int, CreditoDeCliente>{};
  for (final g in (r['creditos'] as List? ?? const [])) {
    final documento = _txt((g as Map)['tomador']), nome = _txt(g['tomador_nome']);
    final credito = creditos[chaveDoCliente(documento, nome)] ??= CreditoDeCliente(documento, nome);
    if (g['reservado'] case final Map porAmbiente) {
      credito.reservado = {for (final a in porAmbiente.entries) '${a.key}': _int(a.value)};
    }
    guardas[_int(g['id'])] = credito;
  }
  final nomes = {
    for (final c in (r['contas'] as List? ?? const [])) _int((c as Map)['id']): _txt(c['nome']),
  };
  final porConta = <int, List<LancamentoConta>>{};
  final porId = <int, LancamentoConta>{};
  final partes = <int, _ParteDoCredito>{};
  for (final m in (r['meses'] as List? ?? const [])) {
    final l = LancamentoConta(m as Map);
    porId[l.id] = l;
    final guarda = guardas[l.conta];
    if (guarda == null) {
      (porConta[l.conta] ??= []).add(l);
    } else {
      final parte = partes[l.id] = _ParteDoCredito(
        guarda,
        l,
        // O que era de uma nota vira crédito quando a pendência dela é resolvida.
        desde: m['origem'] == 'emissao' ? _txt(m['alterado_em']) : '',
      );
      guarda._partes.add(parte);
    }
  }
  for (final p in (r['pagamentos'] as List? ?? const [])) {
    final onde = porId[_int((p as Map)['mes'])];
    if (onde == null) continue;
    final de = _int(p['credito']);
    if (de != 0 && de != onde.id && p['estornado'] != true) onde.doCredito += _int(p['valor']);
    (partes[de] ?? (de == 0 ? partes[onde.id] : null))?._contar(p, onde, nomes[onde.conta] ?? '');
  }
  return (
    contas: [
      for (final c in (r['contas'] as List? ?? const []))
        ContaPagamento(c as Map, porConta[_int(c['id'])] ?? const []),
    ],
    creditos: creditos,
  );
}

/// O que aconteceu com o crédito de um cliente.
enum TipoDeMovimento {
  /// O cliente pagou antecipado, ou a nota cancelada dele virou crédito.
  inclusao,

  /// Pagou uma nota ou um saldo devedor.
  uso,

  /// O pagamento feito com ele foi desfeito: o valor voltou.
  devolucao,

  /// A pessoa tirou uma parte, ou ele todo.
  desconto,
}

/// Uma linha do histórico do crédito. Valor em centavos: positivo entra, negativo sai.
class MovimentoDoCredito {
  MovimentoDoCredito(
    this.tipo, {
    required this.quando,
    required this.quem,
    required this.valor,
    required this.titulo,
    required this.operacao,
    required this.observacao,
    required this.ambiente,
  });

  final TipoDeMovimento tipo;

  /// AAAA-MM-DDTHH:MM:SS
  final String quando;
  final String quem, titulo;

  /// Como entrou ou saiu, com o identificador da transação: "Pix - E123".
  final String operacao;

  /// O que a pessoa escreveu (as observações ou o motivo) ou, no uso, a conta de pagamento.
  final String observacao;

  /// Em que ambiente conta (em branco: nos dois).
  final String ambiente;
  int valor;

  /// Quanto ficou depois dele.
  int saldo = 0;

  /// O que o núcleo tirou de mais de uma parte do crédito é uma linha só.
  bool _continua(MovimentoDoCredito o) =>
      tipo == o.tipo &&
      quando == o.quando &&
      titulo == o.titulo &&
      operacao == o.operacao &&
      observacao == o.observacao &&
      ambiente == o.ambiente &&
      valor.sign == o.valor.sign;
}

/// Uma inclusão de crédito, como o núcleo guarda: o que entrou e o que já saiu dela.
class _ParteDoCredito {
  _ParteDoCredito(this.credito, this.lancamento, {required this.desde});
  final CreditoDeCliente credito;
  final LancamentoConta lancamento;
  final String desde;
  int entrou = 0;

  /// O dinheiro que entrou, já sem o que a pessoa descontou, e o dia dele.
  int recebido = 0;
  String recebidoEm = '';

  /// Uma correção para mais, que se podia fazer até 23/12/2026: soma, mas não é outro pagamento.
  bool correcao = false;

  /// O que já saiu, por ambiente: a nota de homologação não gasta o crédito de produção.
  final _saiu = {'1': 0, '2': 0};

  int disponivelEm(String ambiente) {
    if (lancamento.cancelado || !lancamento.valeEm(ambiente)) return 0;
    final resta = entrou - _saiu[ambiente]!;
    return resta > 0 ? resta : 0;
  }

  /// Soma o pagamento [p], que está no lançamento [onde], e o conta no histórico.
  void _contar(Map<Object?, Object?> p, LancamentoConta onde, String conta) {
    final valor = _int(p['valor']);
    final estornado = p['estornado'] == true;
    final forma = _txt(p['forma']);
    final operacao = [
      rotuloForma(forma),
      if (_txt(p['id_transacao']) case final id when id.isNotEmpty) id,
    ].join(' - ');
    void anotar(
      TipoDeMovimento tipo,
      int valor,
      String titulo,
      String observacao, {
      String operacao = '',
      String prefixo = 'criado',
      String? quando,
    }) => credito._movimentos.add(
      MovimentoDoCredito(
        tipo,
        quando: quando ?? _txt(p['${prefixo}_em']),
        quem: _txt(p['${prefixo}_por']),
        valor: valor,
        titulo: titulo,
        operacao: operacao,
        observacao: observacao,
        ambiente: lancamento.ambiente.isEmpty ? onde.ambiente : lancamento.ambiente,
      ),
    );

    final motivo = _txt(p['motivo_estorno']);
    if (_int(p['credito']) == 0) {
      if (!estornado) {
        entrou += valor;
        recebido += valor;
        recebidoEm = _txt(p['data']);
        correcao = forma == 'ajuste';
      }
      anotar(
        TipoDeMovimento.inclusao,
        valor,
        'Crédito incluído',
        // O que veio de uma nota sem efeito diz de qual.
        lancamento.observacao.isNotEmpty || lancamento.descricao == 'Crédito de cliente'
            ? lancamento.observacao
            : lancamento.descricao,
        operacao: operacao,
        quando: desde.isEmpty ? null : desde,
      );
      if (estornado) {
        anotar(TipoDeMovimento.desconto, -valor, 'Crédito descontado', motivo, prefixo: 'estornado');
      }
      return;
    }
    if (!estornado) {
      for (final a in _saiu.keys.toList()) {
        if (onde.valeEm(a)) _saiu[a] = _saiu[a]! + valor;
      }
    }
    if (onde.id == lancamento.id) {
      if (!estornado) recebido -= valor;
      anotar(
        TipoDeMovimento.desconto,
        -valor,
        'Crédito descontado',
        _txt(p['observacao']),
        operacao: operacao,
      );
      if (estornado) {
        anotar(TipoDeMovimento.devolucao, valor, 'Desconto desfeito', motivo, prefixo: 'estornado');
      }
      return;
    }
    // O estornado guarda a nota mesmo depois de o lançamento perder a dele.
    final nota = _txt(p['nota_numero']);
    final emContingencia = _txt(p['nota_chave']).startsWith('fila:');
    final (em, de) = nota.isEmpty
        ? ('em "${onde.descricao}"', 'de "${onde.descricao}"')
        : emContingencia
        ? ('na DPS nº $nota', 'da DPS nº $nota')
        : ('na NFS-e nº $nota', 'da NFS-e nº $nota');
    final daConta = conta.isEmpty ? '' : 'Conta: $conta';
    anotar(TipoDeMovimento.uso, -valor, 'Crédito utilizado $em', daConta);
    if (estornado) {
      anotar(TipoDeMovimento.devolucao, valor, 'Crédito devolvido $de', motivo, prefixo: 'estornado');
    }
  }
}

/// O crédito de um cliente: um valor só, fora das contas, que serve de forma de pagamento em qualquer uma
/// delas.
class CreditoDeCliente {
  CreditoDeCliente(this.tomador, this.cliente);
  final String tomador, cliente;
  final _partes = <_ParteDoCredito>[];
  final _movimentos = <MovimentoDoCredito>[];

  /// O dinheiro que entrou como crédito, no dia em que entrou, já sem o que foi descontado dele. A [correcao]
  /// soma, mas não é outro pagamento.
  Iterable<({String data, int valor, String ambiente, bool correcao})> get recebimentos => [
    for (final p in _partes)
      if (p.recebido > 0)
        (data: p.recebidoEm, valor: p.recebido, ambiente: p.lancamento.ambiente, correcao: p.correcao),
  ];

  /// O que as notas em emissão vão usar, por ambiente: ninguém mais conta com ele.
  Map<String, int> reservado = const {};

  int disponivelEm(String ambiente) =>
      math.max(0, _partes.fold(0, (a, p) => a + p.disponivelEm(ambiente)) - (reservado[ambiente] ?? 0));

  /// O que entrou e saiu dele em [ambiente], do mais novo para o mais antigo, com quanto ficou em cada vez.
  List<MovimentoDoCredito> movimentosEm(String ambiente) {
    final juntos = <MovimentoDoCredito>[];
    for (final m in _movimentos) {
      if (m.ambiente.isNotEmpty && m.ambiente != ambiente) continue;
      final igual = juntos.where(m._continua).firstOrNull;
      if (igual != null) {
        igual.valor += m.valor;
        continue;
      }
      juntos.add(
        MovimentoDoCredito(
          m.tipo,
          quando: m.quando,
          quem: m.quem,
          valor: m.valor,
          titulo: m.titulo,
          operacao: m.operacao,
          observacao: m.observacao,
          ambiente: m.ambiente,
        ),
      );
    }
    // No mesmo segundo, o que entra vem antes do que sai; fora isso, a ordem em que foi feito.
    final ordem = juntos.indexed.toList()
      ..sort((a, b) {
        final quando = a.$2.quando.compareTo(b.$2.quando);
        if (quando != 0) return quando;
        final entra = b.$2.valor.sign.compareTo(a.$2.valor.sign);
        return entra != 0 ? entra : a.$1.compareTo(b.$1);
      });
    var saldo = 0;
    for (final (_, m) in ordem) {
      saldo += m.valor;
      if (saldo < 0) saldo = 0;
      m.saldo = saldo;
    }
    return [for (final (_, m) in ordem.reversed) m];
  }
}

/// Uma nota sem efeito que espera a pessoa decidir o que fazer com o que estava vinculado a ela.
class NotaPendente {
  NotaPendente(this.conta, this.partes);
  final ContaPagamento conta;
  final List<LancamentoConta> partes;

  String get chave => partes.first.notaChave;

  /// "NFS-e nº 118, cancelada em 22/12/2026".
  String get titulo => partes.first.pendenciaTitulo;

  /// O envio foi cancelado, mas a SEFIN ainda não confirmou que não tem a nota.
  bool get semConfirmacao => partes.first.pendencia == 'conferir';
  int get recebido => partes.fold(0, (a, m) => a + m.recebido);
  int get doCredito => partes.fold(0, (a, m) => a + m.doCredito);

  /// O que faltava receber, por parcela.
  List<LancamentoConta> get abertas => [for (final m in partes) if (m.valor > m.recebido) m];
}

/// PENDÊNCIAS: a conta que o programa cria sozinho para o cliente com notas sem efeito. Não se edita nem
/// se exclui; some quando a última é resolvida.
class PendenciasDoCliente {
  PendenciasDoCliente(this.tomador, this.cliente, this.notas);
  static const nome = 'PENDÊNCIAS';
  final String tomador, cliente;
  final List<NotaPendente> notas;

  String get chave => 'p$tomador|${tomador.isEmpty ? cliente : ''}';
  int get recebido => notas.fold(0, (a, n) => a + n.recebido);
  String get rotulo => notas.length == 1 ? '1 pendência' : '${notas.length} pendências';
  late final busca = TextoDeBusca(
    '$cliente $tomador $nome ${notas.map((n) => '${n.titulo} ${n.conta.nome}').join(' ')}',
  );

  /// As pendências das [contas], por cliente.
  static List<PendenciasDoCliente> das(List<ContaPagamento> contas) {
    final clientes = <String, PendenciasDoCliente>{};
    for (final c in contas) {
      final porNota = <String, List<LancamentoConta>>{};
      for (final m in c.pendentes) {
        (porNota[m.notaChave] ??= []).add(m);
      }
      if (porNota.isEmpty) continue;
      final p = PendenciasDoCliente(c.tomador, c.cliente, []);
      (clientes[p.chave] ??= p).notas.addAll([
        for (final partes in porNota.values) NotaPendente(c, partes),
      ]);
    }
    return clientes.values.toList();
  }
}

/// As contas de um cliente. Sem documento, ele é reconhecido pelo nome.
List<ContaPagamento> contasDoCliente(
  List<ContaPagamento> contas,
  String tomador,
  String cliente,
) => [
  for (final c in contas)
    if (c.tomador == tomador && (tomador.isNotEmpty || c.cliente == cliente)) c,
];

/// Um mês depois de [data], no mesmo dia ([dia]) ou no último do mês quando ele não existe.
DateTime mesSeguinte(DateTime data, {int? dia}) {
  final seguinte = DateTime(data.year, data.month + 1);
  final fim = DateTime(seguinte.year, seguinte.month + 1, 0).day;
  final alvo = dia ?? data.day;
  return DateTime(seguinte.year, seguinte.month, alvo > fim ? fim : alvo);
}
