part of 'pagamentos.dart';

/// As janelas do módulo Pagamentos: a conta com um registro por NFS-e ou lançamento, os pagamentos de uma
/// nota, o lançamento feito à mão, a baixa e as perguntas de cancelar, desativar, estornar e excluir. As
/// PENDÊNCIAS e a exclusão em lote ficam em pagamentos_pendencias.dart; Gerenciar clientes, em
/// pagamentos_clientes.dart; Gerenciar crédito, em pagamentos_credito.dart; o nome da conta, em
/// conta_pagamento.dart.
extension JanelasDePagamentos on PagamentosState {
  /// Cabeçalho das janelas do módulo: ícone, título e o "X" (como Vincular pagamento). [depois]: um botão
  /// logo depois do título.
  LinhaTitulo _tituloJanela(
    IconData icone,
    String titulo,
    String id, {
    Widget? depois,
    Color? cor,
  }) => app.tituloComX(
    lin(
      [
        Ico(icone, cor: cor, idLayout: 'Pagamentos.janela.$id.icone'),
        Flexible(child: textoTitulo(titulo, cor: cor)),
        ?depois,
      ],
      espaco: 10,
      idLayout: 'Grupo.pagamentos.janela.$id.titulo',
    ),
  );

  /// "Cliente: X  •  Conta de pagamento: Y", a linha que situa as janelas. [registro]: a nota ou o
  /// lançamento de que se trata.
  Widget _clienteEConta(ContaPagamento c, [String registro = '']) => _linhaQueSitua(
    [
      'Cliente: ${c.cliente}',
      'Conta de pagamento: ${c.nome}',
      if (registro.isNotEmpty) registro,
    ].join('  •  '),
    'janela',
  );

  // ---- a conta -------------------------------------------------------------------------- //

  ContaPagamento? get _contaAberta => _visiveis.where((c) => c.id == _contaDaJanela).firstOrNull;

  /// Depois de cada leitura: as janelas acompanham, e fecham se o que mostravam deixou de existir.
  void _atualizarJanelas() {
    void acompanhar(Dialogo? j, bool existe) {
      if (j == null || !j.aberto) return;
      existe ? j.atualizar() : app.fecharEsta(j);
    }

    final conta = _contaAberta != null;
    if (_janelaDaConta?.aberto ?? false) _filtrarRegistros();
    acompanhar(_janelaDaConta, conta);
    acompanhar(_janelaDoLote, conta);
    acompanhar(_janelaDasPendencias, _pendenciasAbertas != null);
    _refazerCliente?.call();
    _refazerCredito?.call();
  }

  /// Os registros que a janela mostra: na ordem da conta e só os que casam com a pesquisa.
  void _filtrarRegistros() {
    final termos = _pedacos(_buscaDaJanela?.text ?? '');
    _registrosDaJanela = [
      for (final r in _contaAberta?.registros ?? const <RegistroConta>[])
        if (termos.isEmpty || termos.every(_textoDoRegistro(r).contains)) r,
    ];
  }

  /// O que se separa por espaço, cada pedaço sem acento nem pontuação. A data e o valor ficam inteiros
  /// ("12/2026" é "122026"): na regra das outras listas, "12" e "2026" soltos achariam quase tudo aqui.
  List<String> _pedacos(String texto) => [
    for (final t in texto.split(RegExp(r'\s+')))
      if (buscaCompacta(t) case final p when p.isNotEmpty) p,
  ];

  /// O que a pesquisa enxerga num registro: o que está na linha e nos detalhes dela.
  String _textoDoRegistro(RegistroConta r) => _buscaDoRegistro[r.chave] ??= _pedacos(
    [
      r.titulo,
      r.nome,
      r.apoio,
      r.rotulo,
      for (final m in r.partes) ...[
        dataIsoParaBr(m.vencimento),
        reais(m.valor),
        reais(m.saldo),
        m.observacao,
        m.motivoCancelamento,
        for (final p in _pagamentosDe[m.id] ?? const <Map<String, dynamic>>[]) ...[
          dataIsoParaBr(p['data'] as String),
          reais(_int(p['valor'])),
          rotuloForma(p['forma'] as String),
          '${p['id_transacao'] ?? ''} ${p['observacao'] ?? ''}',
          if (p['estornado'] == true) 'Estornado ${p['motivo_estorno'] ?? ''}',
        ],
      ],
    ].join(' '),
  ).join(' ');

  /// "Cliente: X  •  documento  •  Serviço: Y".
  String _situaConta(ContaPagamento c) => [
    'Cliente: ${c.cliente}',
    if (c.tomador.isNotEmpty) _docLegivel(c.tomador),
    c.deServico ? 'Serviço: ${c.servicoNome}' : ContaPagamento.deControle,
  ].join('  •  ');

  /// A linha que situa a janela; a dica mostra cada parte numa linha.
  Widget _linhaQueSitua(String texto, String id) => Tx(
    texto,
    tam: Letra.apoio,
    cor: Theme.of(context).colorScheme.onSurfaceVariant,
    linhas: 1,
    corte: TextOverflow.ellipsis,
    dica: texto.replaceAll('  •  ', '\n'),
    idLayout: 'Pagamentos.$id.cliente',
  );

  void _abrirConta(ContaPagamento conta) {
    _contaDaJanela = conta.id;
    _expandidos.clear();
    if (conta.registros.length == 1) _expandidos.add(conta.registros.first.chave);
    registrar('Pagamentos: janela da conta ${conta.id} aberta.');
    late final Dialogo d;
    late final TextEditingController busca;
    // O cliente e o serviço não mudam com a janela aberta: o documento é formatado uma vez.
    final situa = conta.deServico
        ? _situaConta(conta)
        : _situaCliente((documento: conta.tomador, nome: conta.cliente));
    d = Dialogo(
      titulo: (_) => _tituloJanela(
        Icons.account_balance_wallet_outlined,
        _contaAberta?.nome ?? '',
        'conta',
        cor: conta.deServico ? null : corAviso,
        depois: BotaoIcone(
          Icones.historico,
          dica: 'Histórico',
          largura: Medida.botaoDaLinha,
          altura: Medida.botaoDaLinha,
          tamanho: Medida.iconeDaLinha,
          estilo: estiloBotaoDaLinha,
          aoClicar: () {
            final c = _contaAberta;
            if (c == null) return;
            abrirHistorico(
              app,
              situa: 'Conta de pagamento: ${c.nome}  •  ${_situaConta(c)}',
              filtro: {'conta': c.id},
            );
          },
          idLayout: 'Pagamentos.janelaConta.historico',
        ),
      ),
      largura: TamanhosPagamentos.janelaConta.largura,
      conteudo: (context) {
        final c = _contaAberta;
        if (c == null) return const SizedBox.shrink();
        final cores = Theme.of(context).colorScheme;
        final r = c.resumo;
        final registros = _registrosDaJanela;
        return SizedBox(
          height: TamanhosPagamentos.alturaConta,
          child: col(
            [
              lin(
                [
                  cartaoDeValor(
                    context,
                    'contaAberto',
                    'Em aberto',
                    reais(r.saldo),
                    cores.primary,
                    r.abertos == 0
                        ? 'Nada a receber'
                        : 'Próximo: ${dataIsoParaBr(r.vencimento)}',
                  ),
                  cartaoDeValor(
                    context,
                    'contaVencido',
                    'Vencido',
                    reais(r.vencido),
                    r.vencido > 0 ? cores.error : cores.onSurfaceVariant,
                    switch (r.vencidos) {
                      0 => 'Nada vencido',
                      1 => '1 vencimento',
                      _ => '${r.vencidos} vencimentos',
                    },
                  ),
                  cartaoDeValor(
                    context,
                    'contaRecebido',
                    'Recebido',
                    reais(r.recebido),
                    r.recebido > 0 ? corConfirmar : cores.onSurfaceVariant,
                    'Em todos os lançamentos',
                  ),
                  // O crédito é do cliente, não da conta: só aparece quando há o que usar.
                  if (_creditoDe(c.tomador, c.cliente) case final credito when credito > 0)
                    _cartaoDoCredito(context, credito),
                ],
                idLayout: 'Grupo.pagamentos.janelaConta.cartoes',
              ),
              if (c.deServico)
                _linhaQueSitua(situa, 'janelaConta')
              else
                lin(
                  [
                    Flexible(
                      child: _linhaQueSitua(situa, 'janelaConta'),
                    ),
                    Tx(
                      ContaPagamento.deControle,
                      tam: Letra.apoio,
                      peso: FontWeight.w600,
                      cor: corAviso,
                      linhas: 1,
                      idLayout: 'Pagamentos.janelaConta.deControle',
                    ),
                  ],
                  justa: true,
                  idLayout: 'Grupo.pagamentos.janelaConta.situa',
                ),
              CampoTexto(
                controle: busca,
                rotulo: 'Pesquisar nota, nome, valor ou pagamento',
                iconePrefixo: const Icon(Icons.search),
                largura: TamanhosPagamentos.buscaNaConta.largura,
                aoMudar: (_) {
                  _filtrarRegistros();
                  d.atualizar();
                },
                idLayout: TamanhosPagamentos.buscaNaConta.id,
              ),
              Expanded(
                child: Ct(
                  borda: Border.all(color: cores.outlineVariant),
                  raio: BorderRadius.circular(10),
                  child: col(
                    [
                      _cabecalhoDosRegistros(cores, deServico: c.deServico),
                      divisor(altura: 1),
                      Expanded(
                        child: registros.isEmpty
                            ? Center(
                                child: Tx(
                                  c.lancamentos.isNotEmpty
                                      ? 'Nenhum lançamento encontrado.'
                                      : c.deServico
                                      ? 'As notas deste serviço entram aqui quando você emite com '
                                            '"Vincular pagamento".'
                                      : 'Nenhum lançamento nesta conta.',
                                  cor: cores.onSurfaceVariant,
                                  idLayout: 'Pagamentos.janelaConta.semLancamentos',
                                ),
                              )
                            : ListView.builder(
                                itemCount: registros.length,
                                itemBuilder: (context, i) => KeyedSubtree(
                                  key: ValueKey(registros[i].chave),
                                  child: _registro(context, d, c, registros[i]),
                                ),
                              ),
                      ),
                    ],
                    espaco: 0,
                    idLayout: 'Grupo.pagamentos.janelaConta.registros',
                  ),
                ),
              ),
            ],
            idLayout: 'Grupo.pagamentos.janelaConta',
          ),
        );
      },
      acaoEsquerda: (_) => lin(
        [
          // O menu abre embaixo do próprio botão (o Builder dá o lugar dele).
          Builder(
            builder: (botao) => Botao.contorno(
              'Gerenciar conta',
              icone: Icons.tune,
              aoClicar: () {
                final c = _contaAberta;
                if (c == null) return;
                unawaited(abrirMenuDoBotao(botao, 'Gerenciar conta', _acoesDaConta(c)));
              },
              idLayout: 'Pagamentos.janelaConta.gerenciar',
            ),
          ),
          // Na conta de um serviço só entram as notas emitidas.
          if (!conta.deServico)
            Botao.contorno(
              'Novo lançamento',
              icone: Icones.incluir,
              aoClicar: () {
                final c = _contaAberta;
                if (c != null) _lancar(c);
              },
              idLayout: 'Pagamentos.janelaConta.novoLancamento',
            ),
        ],
        justa: true,
        idLayout: 'Grupo.pagamentos.janelaConta.acoes',
      ),
      acoes: (_) => [
        Botao.texto(
          'Fechar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.janelaConta.fechar',
        ),
      ],
      aoFechar: () => _janelaDaConta = _buscaDaJanela = null,
      idLayout: 'Janela.pagamentos.conta',
    );
    busca = _buscaDaJanela = d.texto();
    _janelaDaConta = d;
    _filtrarRegistros();
    app.mostrarDialogo(d);
  }

  /// À direita sobra o lugar da barra de rolagem, para ela não encostar no "...".
  static const _folgaDaLinha = EdgeInsets.fromLTRB(10, 6, 10 + Rolagem.larguraDaBarra, 6);

  Widget _cabecalhoDosRegistros(ColorScheme cores, {required bool deServico}) {
    Widget rotulo(String texto) => Tx(
      texto,
      tam: Letra.apoio,
      peso: FontWeight.w600,
      cor: cores.onSurfaceVariant,
      linhas: 1,
      idLayout: 'Pagamentos.registro.coluna:$texto',
    );
    return Ct(
      padding: _folgaDaLinha.copyWith(top: 8, bottom: 8),
      child: _colunasDoRegistro(
        const SizedBox(width: Medida.iconeDaLinha),
        rotulo(deServico ? 'NFS-e' : 'Lançamento'),
        rotulo('Vencimento'),
        rotulo('Valor'),
        rotulo('Em aberto'),
        rotulo('Situação'),
        const SizedBox(width: Medida.botaoDaLinha),
      ),
    );
  }

  /// As colunas da lista de registros: o cabeçalho, as linhas e as parcelas usam as mesmas larguras.
  Widget _colunasDoRegistro(
    Widget seta,
    Widget nome,
    Widget vencimento,
    Widget valor,
    Widget aberto,
    Widget situacao,
    Widget menu,
  ) => lin(
    [
      seta,
      Expanded(child: nome),
      Ct(largura: 84, alinhar: Alignment.center, child: vencimento),
      Ct(largura: 104, alinhar: Alignment.centerRight, child: valor),
      Ct(largura: 104, alinhar: Alignment.centerRight, child: aberto),
      Ct(largura: 96, alinhar: Alignment.center, child: situacao),
      menu,
    ],
    idLayout: 'Grupo.pagamentos.registro',
  );

  /// Um registro: a linha inteira abre e fecha os detalhes, com o realce de hover das tabelas.
  Widget _registro(BuildContext context, Dialogo d, ContaPagamento c, RegistroConta r) {
    final cores = Theme.of(context).colorScheme;
    final aberto = _expandidos.contains(r.chave);
    final cor = r.cancelado ? cores.onSurfaceVariant : null;
    final saldo = r.resumo.saldo;
    return Ct(
      borda: Border(bottom: BorderSide(color: cores.outlineVariant)),
      child: col(
        [
          LinhaClicavel(
            padding: _folgaDaLinha,
            aoClicar: () {
              aberto ? _expandidos.remove(r.chave) : _expandidos.add(r.chave);
              Trilha.acao(context, '${aberto ? 'fechou' : 'abriu'} os detalhes de ${r.nome}');
              d.atualizar();
            },
            idLayout: 'Pagamentos.registro.linha',
            child: _colunasDoRegistro(
              Ico(
                aberto ? Icons.expand_less : Icons.expand_more,
                tamanho: Medida.iconeDaLinha,
                cor: cores.onSurfaceVariant,
                idLayout: 'Pagamentos.registro.seta',
              ),
              col(
                [
                  Tx(
                    r.titulo,
                    peso: FontWeight.w600,
                    cor: cor,
                    linhas: 1,
                    corte: TextOverflow.ellipsis,
                    dica: r.titulo,
                    idLayout: 'Pagamentos.registro.titulo',
                  ),
                  if (r.apoio case final apoio when apoio.isNotEmpty)
                    Tx(
                      apoio,
                      tam: Letra.apoio,
                      cor: cores.onSurfaceVariant,
                      linhas: 1,
                      corte: TextOverflow.ellipsis,
                      dica: apoio,
                      idLayout: 'Pagamentos.registro.apoio',
                    ),
                ],
                espaco: 1,
                justa: true,
                idLayout: 'Grupo.pagamentos.registro.titulos',
              ),
              Tx(
                dataIsoParaBr(r.vencimento),
                cor: r.situacao == 'vencida' ? cores.error : cor,
                idLayout: 'Pagamentos.registro.vencimento',
              ),
              Tx(reais(r.valor), cor: cor, idLayout: 'Pagamentos.registro.valor'),
              Tx(
                reais(saldo),
                cor: cor,
                peso: saldo > 0 ? FontWeight.w600 : null,
                idLayout: 'Pagamentos.registro.aberto',
              ),
              _selo(r.situacao, r.rotulo),
              _menuDoRegistro(c, r),
            ),
          ),
          if (aberto) _detalhes(context, c, r),
        ],
        espaco: 0,
        justa: true,
        idLayout: 'Grupo.pagamentos.registro.item',
      ),
    );
  }

  /// O "..." do registro. Receber, agendar e corrigir têm um caminho só: a janela Gerenciar pagamentos. No que
  /// foi lançado à mão numa conta de controle também se edita o nome e, sem nada recebido, se exclui.
  MenuMais _menuDoRegistro(ContaPagamento c, RegistroConta r) => MenuMais(
    () {
      final valendo = [for (final m in r.partes) if (!m.cancelado) m];
      return [
        if (!r.cancelado) ...[
          _item(Icons.payments_outlined, 'Gerenciar pagamentos', () => _gerenciarPagamentos(c, r)),
          if (!r.temNota) _item(Icones.editar, 'Editar nome', () => _editarNome(c, r)),
        ],
        if (valendo.isEmpty)
          _item(Icons.settings_backup_restore, 'Reabrir', () => _reabrir(r.partes))
        else
          _item(Icons.block, 'Cancelar lançamento', () => _cancelar(r.nome, valendo)),
        if (!c.deServico && r.recebido == 0)
          _item(Icones.excluir, 'Excluir lançamento', () => _excluir(r.nome, r.partes)),
      ];
    },
  );

  /// O que fica guardado no registro: as parcelas (quando há mais de uma), motivo do cancelamento,
  /// observações e os pagamentos.
  Widget _detalhes(BuildContext context, ContaPagamento c, RegistroConta r) {
    final cores = Theme.of(context).colorScheme;
    if (r.partes.length == 1) {
      return Ct(
        padding: EdgeInsets.fromLTRB(40, 4, _folgaDaLinha.right, 12),
        child: _detalhesDe(context, r.primeiro),
      );
    }
    return col(
      [
        for (final m in r.partes)
          KeyedSubtree(
            key: ValueKey(m.id),
            child: Ct(
              borda: Border(top: BorderSide(color: cores.outlineVariant)),
              padding: _folgaDaLinha,
              child: col(
                [
                  _colunasDoRegistro(
                    const SizedBox(width: Medida.iconeDaLinha),
                    Tx(
                      r.parcela(m),
                      cor: m.cancelado ? cores.onSurfaceVariant : null,
                      idLayout: 'Pagamentos.parcela.titulo',
                    ),
                    Tx(
                      dataIsoParaBr(m.vencimento),
                      cor: m.situacao == 'vencida' ? cores.error : null,
                      idLayout: 'Pagamentos.parcela.vencimento',
                    ),
                    Tx(reais(m.valor), idLayout: 'Pagamentos.parcela.valor'),
                    Tx(reais(m.saldo), idLayout: 'Pagamentos.parcela.aberto'),
                    _selo(m.situacao, rotuloDaSituacao(m.situacao)),
                    const SizedBox(width: Medida.botaoDaLinha),
                  ),
                  Ct(
                    padding: const EdgeInsets.only(left: 30, bottom: 6),
                    child: _detalhesDe(context, m),
                  ),
                ],
                espaco: 4,
                justa: true,
                idLayout: 'Grupo.pagamentos.parcela',
              ),
            ),
          ),
      ],
      espaco: 0,
      justa: true,
      idLayout: 'Grupo.pagamentos.registro.parcelas',
    );
  }

  Widget _detalhesDe(BuildContext context, LancamentoConta m) {
    final cores = Theme.of(context).colorScheme;
    final linhas = _pagamentosDe[m.id] ?? const <Map<String, dynamic>>[];
    Widget nota(String texto, String id) => Tx(
      texto,
      tam: Letra.apoio,
      cor: cores.onSurfaceVariant,
      idLayout: 'Pagamentos.registro.$id',
    );
    return col(
      [
        if (m.motivoCancelamento.isNotEmpty) nota('Cancelado: ${m.motivoCancelamento}', 'motivo'),
        if (m.observacao.isNotEmpty) nota('Observações: ${m.observacao}', 'observacao'),
        if (linhas.isEmpty)
          nota('Nenhum pagamento registrado.', 'semPagamento')
        else
          col(
            [
              for (final (i, p) in linhas.indexed)
                KeyedSubtree(
                  key: ValueKey(p['id']),
                  child: _pagamento(context, m, p, i + 1, ultimo: i == linhas.length - 1),
                ),
            ],
            espaco: 0,
            justa: true,
            idLayout: 'Grupo.pagamentos.registro.pagamentos',
          ),
      ],
      justa: true,
      idLayout: 'Grupo.pagamentos.registro.detalhes',
    );
  }

  /// Um pagamento do lançamento [m].
  Widget _pagamento(
    BuildContext context,
    LancamentoConta m,
    Map<String, dynamic> p,
    int n, {
    required bool ultimo,
  }) {
    final cores = Theme.of(context).colorScheme;
    final estornado = p['estornado'] == true;
    final idt = (p['id_transacao'] as String?) ?? '';
    final detalhes = [
      rotuloForma(p['forma'] as String),
      if (idt.isNotEmpty) 'Identificador: $idt',
    ].join('  ·  ');
    final estorno =
        'Estornado em ${dataIsoParaBr((p['estornado_em'] as String? ?? '').split('T').first)}: '
        '${p['motivo_estorno']}';
    return Stack(
      children: [
        Positioned(
          left: 10,
          top: 26,
          bottom: 0,
          width: 2,
          child: Ct(cor: ultimo ? Colors.transparent : cores.primary.withValues(alpha: .3)),
        ),
        Positioned(
          left: 0,
          top: 4,
          child: Ct(
            largura: 22,
            altura: 22,
            alinhar: Alignment.center,
            cor: estornado ? cores.surfaceContainerHighest : cores.primary,
            raio: BorderRadius.circular(11),
            child: Tx(
              '$n',
              tam: Letra.apoio,
              peso: FontWeight.w700,
              cor: estornado ? cores.onSurfaceVariant : cores.onPrimary,
              idLayout: 'Pagamentos.pagamento.numero',
            ),
          ),
        ),
        Ct(
          padding: EdgeInsets.only(left: 34, bottom: ultimo ? 0 : 14),
          child: lin(
            [
              Ico(
                iconeForma(p['forma'] as String),
                tamanho: 18,
                cor: cores.onSurfaceVariant,
                idLayout: 'Pagamentos.pagamento.forma',
              ),
              Expanded(
                child: col(
                  [
                    Tx(
                      '${dataIsoParaBr(p['data'] as String)}  ·  ${reais(_int(p['valor']))}',
                      peso: FontWeight.w600,
                      cor: estornado ? cores.onSurfaceVariant : null,
                      tema: estornado
                          ? (_) => const TextStyle(decoration: TextDecoration.lineThrough)
                          : null,
                      idLayout: 'Pagamentos.pagamento.valor',
                    ),
                    Tx(
                      estornado ? estorno : detalhes,
                      tam: Letra.apoio,
                      cor: estornado ? cores.error : cores.onSurfaceVariant,
                      linhas: 1,
                      corte: TextOverflow.ellipsis,
                      dica: estornado ? '${p['motivo_estorno']}' : detalhes,
                      idLayout: 'Pagamentos.pagamento.detalhes',
                    ),
                  ],
                  espaco: 3,
                  justa: true,
                  idLayout: 'Grupo.pagamentos.pagamento.textos',
                ),
              ),
              // O pagamento de uma nota se corrige em Gerenciar pagamentos, no registro dela.
              if (!estornado && !m.temNota)
                BotaoIcone(
                  Icons.undo,
                  dica: 'Estornar este pagamento',
                  largura: Medida.botaoDaLinha,
                  altura: Medida.botaoDaLinha,
                  tamanho: Medida.iconeDaLinha,
                  estilo: estiloBotaoDaLinha,
                  aoClicar: () => _estornar(p),
                  idLayout: 'Pagamentos.pagamento.estornar',
                ),
            ],
            idLayout: 'Grupo.pagamentos.pagamento',
          ),
        ),
      ],
    );
  }

  /// CPF/CNPJ com pontuação, como veio se não der para formatar.
  String _docLegivel(String doc) {
    try {
      return formatarDocumento(doc);
    } catch (_) {
      return doc;
    }
  }

  // ---- perguntas ------------------------------------------------------------------------ //

  /// Pergunta antes de fazer. [comMotivo]: pede também o motivo (de 3 letras em diante), que vai para o
  /// histórico; sem ele, [aoOk] recebe o texto vazio.
  void _perguntar({
    required String titulo,
    required IconData icone,
    required String texto,
    required String botao,
    required Future<bool> Function(String motivo) aoOk,
    bool comMotivo = true,
  }) {
    late final Dialogo d;
    late final TextEditingController motivo;
    var enviando = false;
    d = Dialogo(
      titulo: (_) => _tituloJanela(icone, titulo, 'motivo'),
      largura: TamanhosPagamentos.janelaMotivo.largura,
      conteudo: (_) => col(
        [
          Tx(texto, idLayout: 'Pagamentos.motivo.texto'),
          if (comMotivo)
            CampoTexto(
              controle: motivo,
              rotulo: 'Motivo',
              largura: TamanhosPagamentos.janelaMotivo.largura,
              maximo: 255,
              ocultarContador: true,
              focoInicial: true,
              aoMudar: (_) => d.atualizar(),
              idLayout: 'Pagamentos.motivo.campo',
            ),
        ],
        justa: true,
        idLayout: 'Grupo.pagamentos.motivo',
      ),
      acoes: (_) => [
        Botao.texto(
          'Voltar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.motivo.voltar',
        ),
        Botao(
          botao,
          desabilitado: enviando || (comMotivo && motivo.text.trim().length < 3),
          aoClicar: () async {
            enviando = true;
            d.atualizar();
            if (await aoOk(motivo.text.trim())) {
              app.fecharEsta(d);
            } else {
              enviando = false;
              d.atualizar();
            }
          },
          idLayout: 'Pagamentos.motivo.confirmar',
        ),
      ],
      idLayout: 'Janela.pagamentos.motivo',
    );
    motivo = d.texto();
    app.mostrarDialogo(d);
  }

  /// Exclui [partes] (as parcelas de uma nota ou o lançamento). Só sem nada recebido: os
  /// pagamentos já estornados saem junto (o menu nem oferece nos outros casos; o núcleo confere).
  void _confirmarExclusaoDe(String nome, List<LancamentoConta> partes) => _confirmarExclusao(
    titulo: 'Excluir lançamento',
    texto: 'Excluir ',
    trechos: [
      emNegrito(nome),
      const TextSpan(text: ', de '),
      emNegrito(reais(partes.fold(0, (a, m) => a + m.valor))),
      TextSpan(
        text:
            '?${_comEstornos(partes)} Não há como desfazer.'
            '${partes.first.temNota ? ' A nota não muda: só sai de Pagamentos.' : ''}',
      ),
    ],
    aoConfirmar: () => _executar('pagamentos.excluir_conta', {
      'meses': [for (final m in partes) m.id],
    }, 'Lançamento excluído.'),
  );

  /// Exclui a conta com tudo o que está nela, nos dois ambientes: pede para digitar a palavra.
  void _confirmarExclusaoDaConta(ContaPagamento c) {
    final lancados = c.inteira.lancamentos;
    final comOsDela = switch (lancados.length) {
      0 => '',
      1 => ', com o lançamento dela',
      final n => ', com os $n lançamentos dela',
    };
    _confirmarExclusao(
      titulo: 'Excluir conta',
      texto:
          'Excluir a conta "${c.nome}", de ${c.cliente}$comOsDela'
          '${_foraDoFiltro(lancados.length, c.lancamentos.length)}?${_comEstornos(lancados)} '
          'Não há como desfazer.',
      digitar: true,
      aoConfirmar: () => _executar('pagamentos.excluir_conta', {
        'conta': c.id,
        'lancamentos': lancados.length,
      }, 'Conta excluída.'),
    );
  }

  String _comEstornos(List<LancamentoConta> lancados) =>
      switch (lancados.fold(0, (n, m) => n + m.pagamentos)) {
        0 => '',
        1 => ' O pagamento já estornado sai junto.',
        final n => ' Os $n pagamentos já estornados saem junto.',
      };

  /// [trechos]: o resto de [texto], com o que vai em negrito. [digitar]: só exclui depois de escrever "delete"
  /// ("deletar", a palavra das outras telas, também serve).
  void _confirmarExclusao({
    required String titulo,
    required String texto,
    required Future<Object?> Function() aoConfirmar,
    List<TextSpan> trechos = const [],
    bool digitar = false,
  }) {
    late final Dialogo d;
    late final TextEditingController palavra;
    late final FocusNode foco;
    Future<void> confirmar() async {
      if (digitar && !const {'delete', 'deletar'}.contains(palavra.text.trim().toLowerCase())) {
        app.toast("Digite exatamente 'delete' para confirmar.", erro: true);
        app.focar(foco);
        return;
      }
      app.fecharEsta(d);
      await aoConfirmar();
    }

    d = Dialogo(
      titulo: (_) => _tituloJanela(Icones.excluir, titulo, 'excluir'),
      largura: TamanhosPagamentos.janelaMotivo.largura,
      conteudo: (_) => col(
        [
          Tx(texto, trechos: trechos, idLayout: 'Pagamentos.excluir.texto'),
          if (digitar)
            CampoTexto(
              controle: palavra,
              rotulo: "Digite 'delete' para confirmar",
              largura: TamanhosPagamentos.palavraDaExclusao.largura,
              foco: foco,
              focoInicial: true,
              aoEnviar: (_) => unawaited(confirmar()),
              idLayout: TamanhosPagamentos.palavraDaExclusao.id,
            ),
        ],
        justa: true,
        idLayout: 'Grupo.pagamentos.excluir',
      ),
      acoes: (_) => [
        Botao.texto(
          'Voltar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.excluir.voltar',
        ),
        Botao(
          'Excluir',
          icone: Icones.excluir,
          // Como o Excluir do cadastro de cliente: texto branco sobre vermelho.
          cor: Colors.white,
          fundo: Colors.red.shade700,
          aoClicar: confirmar,
          idLayout: 'Pagamentos.excluir.confirmar',
        ),
      ],
      idLayout: 'Janela.pagamentos.excluir',
    );
    palavra = d.texto();
    foco = d.foco();
    app.mostrarDialogo(d);
  }

  // ---- lançar --------------------------------------------------------------------------- //

  /// Lança à mão, numa conta de controle, um saldo devedor (com repetição mensal). O que falta ou está errado
  /// aparece no aviso e deixa a borda do campo vermelha.
  void _abrirLancamento(ContaPagamento conta) {
    late final Dialogo d;
    // Numa conta que já tem outro, vem com os dados do último, um mês depois.
    final ultimo = [
      for (final m in conta.lancamentos)
        if (!m.temNota && !m.cancelado) m,
    ].fold<LancamentoConta?>(
      null,
      (a, b) => a == null || b.vencimento.compareTo(a.vencimento) > 0 ? b : a,
    );
    late final TextEditingController nome, valor, vencimento, vezes, obs;
    var repetir = false;
    var enviando = false;
    // Os campos com a borda vermelha.
    final erros = <String>{};

    // A pessoa mexeu no campo: a borda volta ao normal.
    void corrigiu(String campo) {
      if (erros.remove(campo)) d.atualizar();
    }

    int meses() => int.tryParse(vezes.text.trim()) ?? 0;

    /// O primeiro problema: o aviso e os campos dele (todos os que estão errados ficam vermelhos).
    String? conferir() {
      final achados = [
        if (nome.text.trim().isEmpty) ('nome', 'Informe o nome do lançamento.'),
        if (centavosDoCampo(valor.text) <= 0) ('valor', 'Informe o valor.'),
        if (lerDataDoCampo(vencimento.text) == null) ('vencimento', 'Informe o vencimento.'),
        if (repetir && (meses() < 2 || meses() > 60)) ('meses', 'Repetir de 2 a 60 meses.'),
      ];
      erros
        ..clear()
        ..addAll([for (final (campo, _) in achados) campo]);
      return achados.firstOrNull?.$2;
    }

    Future<void> salvar() async {
      if (enviando) return;
      final problema = conferir();
      if (problema != null) {
        d.atualizar();
        registrar('Pagamentos: lançamento recusado na tela: $problema (${erros.join(', ')}).');
        app.toast(problema, erro: true);
        return;
      }
      enviando = true;
      d.atualizar();
      final feito = await _executar(
        'pagamentos.salvar_mes',
        {
          'repetir_meses': repetir ? meses() : 0,
          'mes': {
            'conta': conta.id,
            'descricao': nome.text.trim(),
            'valor': centavosDoCampo(valor.text),
            'vencimento': dataIso(lerDataDoCampo(vencimento.text)),
            'observacao': obs.text.trim(),
          },
        },
        'Lançamento incluído.',
        varios: (ids) => '${ids.length} lançamentos incluídos.',
      );
      if (feito) {
        app.fecharEsta(d);
      } else {
        enviando = false;
        d.atualizar();
      }
    }

    void escolherVencimento() => abrirVencimento(
      app,
      lerDataDoCampo(vencimento.text),
      (dia) {
        vencimento.text = dataBr(dia);
        erros.remove('vencimento');
        d.atualizar();
      },
      titulo: 'Vencimento',
    );

    final largura = TamanhosPagamentos.janelaLancamento.largura!;
    d = Dialogo(
      titulo: (_) => _tituloJanela(Icones.incluir, 'Novo lançamento', 'lancamento'),
      largura: largura,
      conteudo: (context) => col(
        [
          _clienteEConta(conta),
          CampoTexto(
            controle: nome,
            rotulo: 'Nome do lançamento',
            largura: largura,
            maximo: 200,
            ocultarContador: true,
            focoInicial: true,
            comErro: erros.contains('nome'),
            aoMudar: (_) => corrigiu('nome'),
            idLayout: 'Pagamentos.lancamento.nome',
          ),
          Tx(
            'O cliente deve este valor. É um controle à parte das notas: não aparece em Vincular pagamento.',
            tam: Letra.apoio,
            cor: Theme.of(context).colorScheme.onSurfaceVariant,
            idLayout: 'Pagamentos.lancamento.explicacao',
          ),
          lin(
            [
              CampoTexto(
                controle: valor,
                rotulo: 'Valor (R\$)',
                dica: 'R\$ 0,00',
                mascara: brlDigitos,
                largura: TamanhosPagamentos.contaValor.largura,
                comErro: erros.contains('valor'),
                aoMudar: (_) => corrigiu('valor'),
                idLayout: TamanhosPagamentos.contaValor.id,
              ),
              CampoTexto(
                controle: vencimento,
                rotulo: 'Vencimento',
                somenteLeitura: true,
                largura: TamanhosPagamentos.contaVencimento.largura,
                aoTocar: escolherVencimento,
                comErro: erros.contains('vencimento'),
                sufixo: BotaoIcone(
                  Icones.calendario,
                  dica: 'Escolher o vencimento',
                  aoClicar: escolherVencimento,
                  idLayout: 'Pagamentos.lancamento.botaoData',
                ),
                idLayout: TamanhosPagamentos.contaVencimento.id,
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.pagamentos.lancamento.valores',
          ),
          CampoTexto(
            controle: obs,
            rotulo: 'Observações (opcional)',
            largura: largura,
            variasLinhas: true,
            minLinhas: 2,
            maxLinhas: 4,
            maximo: 500,
            ocultarContador: true,
            idLayout: 'Pagamentos.lancamento.observacao',
          ),
          lin(
            [
              Marcar(
                valor: repetir,
                rotulo: 'Repetir mensalmente',
                dica:
                    'Lança um mês por vez, com o mesmo dia de vencimento (no fim do mês quando o '
                    'dia não existe).',
                aoMudar: (v) {
                  repetir = v ?? false;
                  erros.remove('meses');
                  d.atualizar();
                },
                idLayout: 'Pagamentos.lancamento.repetir',
              ),
              if (repetir)
                CampoTexto(
                  controle: vezes,
                  rotulo: 'Meses',
                  dica: '2 a 60',
                  largura: 100,
                  comErro: erros.contains('meses'),
                  mascara: (t) {
                    final dg = soDigitos(t);
                    return dg.length > 2 ? dg.substring(0, 2) : dg;
                  },
                  aoMudar: (_) => corrigiu('meses'),
                  idLayout: 'Pagamentos.lancamento.meses',
                ),
            ],
            idLayout: 'Grupo.pagamentos.lancamento.repetir',
          ),
        ],
        justa: true,
        idLayout: 'Grupo.pagamentos.lancamento',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.lancamento.cancelar',
        ),
        Botao(
          'Lançar',
          icone: Icones.confirmar,
          desabilitado: enviando,
          aoClicar: salvar,
          idLayout: 'Pagamentos.lancamento.salvar',
        ),
      ],
      idLayout: 'Janela.pagamentos.lancamento',
    );
    nome = d.texto(ultimo?.descricao ?? '');
    valor = d.texto(ultimo == null ? '' : reais(ultimo.valor));
    vencimento = d.texto(
      dataBr(switch (lerDataDoCampo(ultimo?.vencimento ?? '')) {
        final dia? => mesSeguinte(dia),
        null => DateUtils.dateOnly(DateTime.now()),
      }),
    );
    vezes = d.texto('12');
    obs = d.texto();
    registrar('Pagamentos: janela Novo lançamento aberta (conta ${conta.id}).');
    app.mostrarDialogo(d);
  }

  // ---- editar o nome e gerenciar os pagamentos -------------------------------------------- //

  /// "Editar nome" do lançamento feito à mão [r]: só o nome. Valor e vencimento mudam em Gerenciar pagamentos.
  void _abrirNomeDoLancamento(ContaPagamento conta, RegistroConta r) {
    late final Dialogo d;
    late final TextEditingController nome;
    late final FocusNode foco;
    var enviando = false;
    var semNome = false;

    Future<void> salvar() async {
      if (enviando) return;
      if (nome.text.trim().isEmpty) {
        semNome = true;
        d.atualizar();
        app.toast('Informe o nome do lançamento.', erro: true);
        return app.focar(foco);
      }
      enviando = true;
      d.atualizar();
      final feito = await _executar('pagamentos.renomear_lancamento', {
        'lancamento': r.primeiro.registro,
        'de': r.primeiro.descricao,
        'nome': nome.text.trim(),
      }, 'Nome do lançamento alterado.');
      if (feito) {
        app.fecharEsta(d);
      } else {
        enviando = false;
        d.atualizar();
      }
    }

    final largura = TamanhosPagamentos.janelaLancamento.largura!;
    d = Dialogo(
      titulo: (_) => _tituloJanela(Icones.editar, 'Editar nome', 'nomeDoLancamento'),
      largura: largura,
      conteudo: (_) => col(
        [
          _clienteEConta(conta),
          CampoTexto(
            controle: nome,
            foco: foco,
            rotulo: 'Nome do lançamento',
            largura: largura,
            maximo: 200,
            ocultarContador: true,
            desabilitado: enviando,
            comErro: semNome,
            aoMudar: (_) {
              if (!semNome) return;
              semNome = false;
              d.atualizar();
            },
            aoEnviar: (_) => unawaited(salvar()),
            idLayout: 'Pagamentos.lancamento.nome',
          ),
        ],
        justa: true,
        idLayout: 'Grupo.pagamentos.nomeDoLancamento',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.nomeDoLancamento.cancelar',
        ),
        Botao(
          'Salvar',
          icone: Icones.confirmar,
          desabilitado: enviando,
          aoClicar: salvar,
          idLayout: 'Pagamentos.nomeDoLancamento.salvar',
        ),
      ],
      idLayout: 'Janela.pagamentos.nomeDoLancamento',
    );
    nome = d.texto(r.primeiro.descricao);
    foco = d.foco();
    registrar(
      'Pagamentos: janela Editar nome aberta (lançamento ${r.primeiro.registro}, conta ${conta.id}).',
    );
    app.mostrarDialogo(d);
    app.focar(foco);
  }

  /// Gerenciar pagamentos: tudo o que o registro tem de recebido e de agendado, em duas abas. Nada é gravado
  /// antes de Salvar. O valor de uma nota não muda; o do lançamento feito à mão passa a ser o que ficou nas
  /// duas abas.
  void _abrirPagamentosDoRegistro(ContaPagamento conta, RegistroConta r) {
    late final Dialogo d;
    late final EditorDePagamentos editor;
    late final FocusNode focoSalvar;
    final partes = [for (final m in r.partes) if (!m.cancelado) m];
    final abertos = [for (final m in partes) if (m.saldo > 0) m];
    final pagos = [
      for (final m in partes)
        for (final p in _pagamentosDe[m.id] ?? const <Map<String, dynamic>>[])
          if (p['estornado'] != true) p,
    ]..sort((a, b) {
      final dia = (a['data'] as String).compareTo(b['data'] as String);
      return dia != 0 ? dia : _int(a['id']).compareTo(_int(b['id']));
    });
    final teste = r.primeiro.ambiente == ambHomologacao;
    // A última mudança que esta janela conhece: o núcleo recusa se outra pessoa salvou depois.
    final versao = partes.fold('', (a, m) => m.alteradoEm.compareTo(a) > 0 ? m.alteradoEm : a);

    /// Os que estavam gravados e a pessoa tirou da janela.
    List<int> sairam(Iterable<int> gravados, ListaPagamentos lista) {
      final ficam = {for (final l in lista.linhas) l.id};
      return [for (final id in gravados) if (!ficam.contains(id)) id];
    }

    Future<void> salvar() async {
      if (editor.parado) return;
      final problema = editor.problema;
      if (problema != null) {
        app.toast(problema, erro: true);
        return editor.mostrarAberta();
      }
      editor.parado = true;
      d.atualizar();
      final agora = editor.aMao && editor.total != editor.valorNota
          ? ' O valor passou de ${reais(editor.valorNota)} para ${reais(editor.total)}.'
          : '';
      final feito = await _executar('pagamentos.salvar_registro', {
        'registro': {
          if (r.temNota) 'nota': r.chave else 'lancamento': r.primeiro.registro,
          'versao': versao,
          'recebidos': editor.recebidosParaNucleo,
          'excluidos': sairam([for (final p in pagos) _int(p['id'])], editor.recebidos),
          'agendados': editor.agendadosParaNucleo,
          'desagendados': sairam([for (final m in abertos) m.id], editor.agendados),
        },
      }, 'Pagamentos ${r.temNota ? 'da' : 'de'} ${r.nome} salvos.$agora');
      if (feito) {
        app.fecharEsta(d);
      } else {
        editor.parado = false;
        d.atualizar();
      }
    }

    d = Dialogo(
      titulo: (_) => tituloDePagamentos(
        app,
        'Gerenciar pagamentos${r.temNota ? ' da ${r.nome}' : ''}${teste ? ' (homologação)' : ''}',
      ),
      largura: TamanhosVincularPagamento.janela.largura,
      conteudo: (context) {
        final partesDaLinha = [
          if (!r.temNota) 'Lançamento: ${r.titulo}',
          'Cliente: ${conta.cliente}',
          if (conta.deServico) 'Serviço: ${conta.servicoNome}',
          'Conta de pagamento: ${conta.nome}',
        ];
        final competencia = r.primeiro.referencia;
        return editor.conteudo(
          context,
          rodape: !r.temNota
              ? editor.total == editor.valorNota
                    ? 'Recebido mais agendado'
                    : 'Antes: ${reais(editor.valorNota)}'
              : competencia.length == 7
              ? 'Competência: ${competencia.substring(5)}/${competencia.substring(0, 4)}'
              : 'O que o cliente paga pela nota',
          situa: partesDaLinha.join('  •  '),
          situaPorExtenso: partesDaLinha.join('\n'),
        );
      },
      acoes: (_) => acoesDePagamentos(
        aoCancelar: () => app.fecharEsta(d),
        aoSalvar: salvar,
        focoSalvar: focoSalvar,
        ocupada: editor.parado,
      ),
      idLayout: 'Janela.pagamentos.registro',
    );
    focoSalvar = d.foco();
    editor = EditorDePagamentos(
      app,
      d,
      valorNota: partes.fold(0, (a, m) => a + m.valor),
      aMao: !r.temNota,
      comBaixa: true,
      aoFechar: () => app.focar(focoSalvar),
    );
    editor.creditoDeProducao = _ambiente != r.primeiro.ambienteDoCredito;
    // O que o registro já usa do crédito continua disponível para ele.
    editor.creditoDoCliente = pagos.fold(
      _creditoDe(conta.tomador, conta.cliente, r.primeiro.ambienteDoCredito),
      (a, p) => p['forma'] == tipoCredito ? a + _int(p['valor']) : a,
    );
    for (final p in pagos) {
      editor.recebidos.linhas.add(
        LinhaPagamento(
          d,
          id: _int(p['id']),
          forma: p['forma'] as String,
          valor: _int(p['valor']),
          data: dataIsoParaBr(p['data'] as String),
          texto: (p['id_transacao'] as String?) ?? '',
          confirmada: true,
        ),
      );
    }
    for (final m in abertos) {
      editor.agendados.linhas.add(
        LinhaPagamento(
          d,
          id: m.id,
          valor: m.saldo,
          data: dataIsoParaBr(m.vencimento),
          texto: m.observacao,
          confirmada: true,
        ),
      );
    }
    registrar(
      'Pagamentos: janela Gerenciar pagamentos aberta '
      '(${r.temNota ? r.nome : 'lançamento ${r.primeiro.registro}'}, ${pagos.length} recebido(s), '
      '${abertos.length} agendado(s), conta ${conta.id}).',
    );
    app.mostrarDialogo(d);
  }
}
