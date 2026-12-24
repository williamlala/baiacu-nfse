part of 'pagamentos.dart';

/// As PENDÊNCIAS de um cliente (o que estava vinculado a notas que perderam o efeito, com o que a pessoa
/// pode fazer) e a exclusão em lote dos lançamentos de uma conta.
extension PendenciasDePagamentos on PagamentosState {
  // ---- PENDÊNCIAS ------------------------------------------------------------------------ //

  PendenciasDoCliente? get _pendenciasAbertas =>
      _pendencias.where((p) => p.chave == _pendenciasDaJanela).firstOrNull;

  void _abrirPendencias(PendenciasDoCliente pendencias) {
    _pendenciasDaJanela = pendencias.chave;
    registrar('Pagamentos: janela das PENDÊNCIAS aberta (${pendencias.notas.length} nota(s)).');
    late final Dialogo d;
    late final ScrollController rolagem;
    d = Dialogo(
      titulo: (_) => _tituloJanela(
        Icons.pending_actions_outlined,
        PendenciasDoCliente.nome,
        'pendencias',
      ),
      largura: TamanhosPagamentos.janelaPendencias.largura,
      conteudo: (context) {
        final p = _pendenciasAbertas;
        if (p == null) return const SizedBox.shrink();
        return ConstrainedBox(
          constraints: const BoxConstraints(maxHeight: TamanhosPagamentos.alturaConta),
          child: col(
            [
              _linhaQueSitua(
                [
                  'Cliente: ${p.cliente}',
                  if (p.tomador.isNotEmpty) _docLegivel(p.tomador),
                ].join('  •  '),
                'janelaPendencias',
              ),
              const Tx(
                'Estas notas perderam o efeito, e o que estava vinculado a elas espera a sua decisão. Nada '
                'daqui conta como recebido nem como a receber.',
                idLayout: 'Pagamentos.pendencias.texto',
              ),
              Flexible(
                child: Rolagem(
                  folgaDaBarra: true,
                  controle: rolagem,
                  child: col(
                    [
                      for (final n in p.notas)
                        KeyedSubtree(key: ValueKey(n.chave), child: _pendencia(context, n)),
                    ],
                    justa: true,
                    idLayout: 'Grupo.pagamentos.pendencias.notas',
                  ),
                ),
              ),
            ],
            justa: true,
            idLayout: 'Grupo.pagamentos.pendencias',
          ),
        );
      },
      acoes: (_) => [
        Botao.texto(
          'Fechar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.pendencias.fechar',
        ),
      ],
      aoFechar: () => _janelaDasPendencias = null,
      idLayout: 'Janela.pagamentos.pendencias',
    );
    rolagem = ScrollController();
    d.aoDescartar(rolagem.dispose);
    _janelaDasPendencias = d;
    app.mostrarDialogo(d);
  }

  /// Uma nota sem efeito: o que estava vinculado a ela e o que fazer.
  Widget _pendencia(BuildContext context, NotaPendente n) {
    final cores = Theme.of(context).colorScheme;
    final agendado = n.abertas;
    Widget linha(String rotulo, String valor, String id) => lin(
      [
        Ct(
          largura: 128,
          child: Tx(
            rotulo,
            cor: cores.onSurfaceVariant,
            idLayout: 'Pagamentos.pendencia.$id.rotulo',
          ),
        ),
        Expanded(child: Tx(valor, idLayout: 'Pagamentos.pendencia.$id')),
      ],
      cruzado: CrossAxisAlignment.start,
      idLayout: 'Grupo.pagamentos.pendencia.$id',
    );
    return Ct(
      borda: Border.all(color: cores.outlineVariant),
      raio: BorderRadius.circular(10),
      padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
      child: col(
        [
          lin(
            [
              Ico(
                Icons.warning_amber_rounded,
                cor: corAviso,
                tamanho: 20,
                idLayout: 'Pagamentos.pendencia.icone',
              ),
              Expanded(
                child: Tx(
                  n.titulo,
                  peso: FontWeight.w600,
                  idLayout: 'Pagamentos.pendencia.titulo',
                ),
              ),
            ],
            espaco: 8,
            idLayout: 'Grupo.pagamentos.pendencia.topo',
          ),
          col(
            [
              linha('Conta', n.conta.nome, 'conta'),
              if (n.recebido > 0)
                linha(
                  'Já recebido',
                  [
                    for (final m in n.partes)
                      for (final p in _pagamentosDe[m.id] ?? const <Map<String, dynamic>>[])
                        if (p['estornado'] != true)
                          '${reais(_int(p['valor']))} em ${dataIsoParaBr(p['data'] as String)} '
                              '(${rotuloForma(p['forma'] as String)})',
                  ].join('\n'),
                  'recebido',
                ),
              if (agendado.isNotEmpty)
                linha(
                  'Faltava receber',
                  [
                    for (final m in agendado)
                      '${reais(m.valor - m.recebido)} com vencimento em ${dataIsoParaBr(m.vencimento)}',
                  ].join('\n'),
                  'agendado',
                ),
            ],
            espaco: 4,
            justa: true,
            idLayout: 'Grupo.pagamentos.pendencia.dados',
          ),
          if (n.semConfirmacao)
            Tx(
              'A SEFIN ainda não confirmou que esta nota não existe. Confira o envio em Consultar antes de '
              'decidir.',
              cor: corAviso,
              idLayout: 'Pagamentos.pendencia.semConfirmacao',
            ),
          const Tx(
            'O que deseja fazer?',
            peso: FontWeight.w600,
            idLayout: 'Pagamentos.pendencia.pergunta',
          ),
          lin(
            n.recebido > 0
                ? [
                    Botao(
                      'Usar em outra nota',
                      icone: Icons.link,
                      aoClicar: () => _usarEmOutraNota(n),
                      idLayout: 'Pagamentos.pendencia.outraNota',
                    ),
                    Botao.contorno(
                      'Deixar como crédito',
                      icone: Icones.credito,
                      aoClicar: () => _deixarComoCredito(n),
                      idLayout: 'Pagamentos.pendencia.credito',
                    ),
                    Botao.contorno(
                      'Devolvido ao cliente',
                      icone: Icons.undo,
                      aoClicar: () => _devolvido(n),
                      idLayout: 'Pagamentos.pendencia.devolvido',
                    ),
                  ]
                : [
                    Botao(
                      'Manter como saldo devedor',
                      icone: Icons.receipt_long_outlined,
                      aoClicar: () => _manterDevedor(n),
                      idLayout: 'Pagamentos.pendencia.devedor',
                    ),
                    Botao.contorno(
                      'Cancelar cobrança',
                      icone: Icons.block,
                      aoClicar: () => _cancelarCobranca(n),
                      idLayout: 'Pagamentos.pendencia.cancelar',
                    ),
                  ],
            quebra: true,
            idLayout: 'Grupo.pagamentos.pendencia.acoes',
          ),
        ],
        justa: true,
        idLayout: 'Grupo.pagamentos.pendencia',
      ),
    );
  }

  Future<bool> _resolver(NotaPendente n, String destino, String sucesso, [String motivo = '']) =>
      _executar('pagamentos.resolver_pendencia', {
        'nota': n.chave,
        'destino': destino,
        'motivo': motivo,
      }, sucesso);

  /// O valor fica como crédito de cliente, e a pessoa vai para o Emitir com ele escolhido: na nota nova, é a
  /// forma "Crédito de cliente" do Vincular pagamento.
  void _usarEmOutraNota(NotaPendente n) => app.exigirPermissao(
    'pagamentos.pendencias',
    () => _perguntar(
      titulo: 'Usar em outra nota',
      icone: Icons.link,
      texto:
          'Os ${reais(n.recebido)} da ${n.titulo}, ficam como crédito de cliente, e a tela Emitir abre com o '
          'cliente escolhido. Em "Vincular pagamento" da nota nova, use a forma "Crédito de cliente".'
          '${_agendadoCancelado(n)}',
      botao: 'Continuar',
      comMotivo: false,
      aoOk: (_) async {
        final feito = await _resolver(
          n,
          tipoCredito,
          'O valor está guardado: em "Vincular pagamento", use a forma "Crédito de cliente".',
        );
        // Depois de a pergunta fechar.
        if (feito) WidgetsBinding.instance.addPostFrameCallback((_) => _irParaEmitir(n.conta.tomador));
        return feito;
      },
    ),
  );

  void _irParaEmitir(String tomador) {
    if (!mounted) return;
    // As janelas de Pagamentos não fazem sentido por cima do Emitir.
    for (final d in [_janelaDasPendencias, _janelaDosClientes]) {
      if (d != null && d.aberto) app.fecharEsta(d);
    }
    app.irPara(0); // Emitir
    if (app.navAtual != 0) return; // sem permissão, a tela não muda
    if (tomador.isNotEmpty) app.emitirPara?.call(tomador);
  }

  /// " O que faltava receber (R$ 100,00) é cancelado."
  String _agendadoCancelado(NotaPendente n) {
    final agendado = n.abertas.fold(0, (a, m) => a + m.valor - m.recebido);
    return agendado > 0 ? ' O que faltava receber (${reais(agendado)}) é cancelado.' : '';
  }

  void _deixarComoCredito(NotaPendente n) => app.exigirPermissao('pagamentos.pendencias', () {
    final novo = n.recebido - n.doCredito;
    _perguntar(
      titulo: 'Deixar como crédito',
      icone: Icones.credito,
      texto: [
        if (novo > 0)
          'Os ${reais(novo)} recebidos somam ao crédito de cliente, para usar numa próxima nota ou num saldo '
              'devedor.',
        if (n.doCredito > 0)
          'Os ${reais(n.doCredito)} pagos com crédito voltam para o crédito do cliente.',
      ].join(' ') + _agendadoCancelado(n),
      botao: 'Deixar como crédito',
      comMotivo: false,
      aoOk: (_) => _resolver(n, tipoCredito, 'Pendência resolvida: o valor ficou como crédito de cliente.'),
    );
  });

  void _devolvido(NotaPendente n) => app.exigirPermissao(
    'pagamentos.pendencias',
    () => _perguntar(
      titulo: 'Devolvido ao cliente',
      icone: Icons.undo,
      texto:
          'Os ${reais(n.recebido)} ficam estornados no histórico, e a cobrança é cancelada. Use quando o '
          'valor foi devolvido ou não chegou a entrar.',
      botao: 'Confirmar devolução',
      aoOk: (motivo) =>
          _resolver(n, 'devolver', 'Pendência resolvida: pagamento estornado.', motivo),
    ),
  );

  void _manterDevedor(NotaPendente n) => app.exigirPermissao(
    'pagamentos.pendencias',
    () => _perguntar(
      titulo: 'Manter como saldo devedor',
      icone: Icons.receipt_long_outlined,
      texto:
          'O cliente continua devendo. A cobrança volta para a conta "${n.conta.nome}", sem nota. Se outra '
          'nota for cobrar este valor, cancele este saldo para não cobrar duas vezes.',
      botao: 'Manter cobrança',
      comMotivo: false,
      aoOk: (_) => _resolver(n, 'devedor', 'Pendência resolvida: ficou como saldo devedor.'),
    ),
  );

  void _cancelarCobranca(NotaPendente n) => app.exigirPermissao(
    'pagamentos.pendencias',
    () => _perguntar(
      titulo: 'Cancelar cobrança',
      icone: Icons.block,
      texto: 'O cliente não deve mais este valor. A cobrança fica cancelada no histórico da conta.',
      botao: 'Cancelar cobrança',
      aoOk: (motivo) => _resolver(n, 'devolver', 'Pendência resolvida: cobrança cancelada.', motivo),
    ),
  );

  // ---- excluir ou cancelar vários --------------------------------------------------------- //

  /// "Editar lançamentos", em Gerenciar conta: marca os registros e cancela ou exclui todos de uma vez.
  /// Com pagamento recebido só dá para cancelar; o que já está cancelado só dá para excluir.
  void _abrirLote(ContaPagamento conta) {
    late final Dialogo d;
    final marcados = <String>{};
    var enviando = false;

    bool podeExcluir(RegistroConta r) => r.recebido == 0;
    bool podeCancelar(RegistroConta r) => !r.cancelado;
    List<RegistroConta> escolhidos() => [
      for (final r in _contaAberta?.registros ?? const <RegistroConta>[])
        if (marcados.contains(r.chave)) r,
    ];
    String quantos(int n) => n == 1 ? '1 lançamento' : '$n lançamentos';

    /// [escolhidos] que não entram na ação, e por quê (dito de um e de vários).
    String fora(int n, String um, String varios) => switch (n) {
      0 => '',
      1 => ' O outro marcado fica como está: $um.',
      _ => ' Os outros $n marcados ficam como estão: $varios.',
    };

    Future<bool> aplicar(
      String metodo,
      List<LancamentoConta> partes,
      Map<String, Object?> args,
      String sucesso,
    ) async {
      enviando = true;
      if (d.aberto) d.atualizar();
      final feito = await _executar(metodo, {
        'meses': [for (final m in partes) m.id],
        ...args,
      }, sucesso);
      enviando = false;
      if (feito) marcados.clear();
      if (d.aberto) d.atualizar();
      return feito;
    }

    void cancelar(List<RegistroConta> alvo, int restantes) {
      final partes = [for (final r in alvo) for (final m in r.partes) if (!m.cancelado) m];
      _perguntar(
        titulo: 'Cancelar lançamentos',
        icone: Icons.block,
        texto:
            'Cancelar ${quantos(alvo.length)}? ${alvo.length == 1 ? 'Sai' : 'Saem'} do que há a receber, e '
            'o que já foi recebido continua no histórico.'
            '${fora(restantes, 'já está cancelado', 'já estão cancelados')}',
        botao: 'Cancelar ${quantos(alvo.length)}',
        aoOk: (motivo) => aplicar(
          'pagamentos.cancelar_conta',
          partes,
          {'motivo': motivo},
          alvo.length == 1 ? 'Lançamento cancelado.' : '${alvo.length} lançamentos cancelados.',
        ),
      );
    }

    void excluir(List<RegistroConta> alvo, int restantes) {
      final partes = [for (final r in alvo) ...r.partes];
      _confirmarExclusao(
        titulo: 'Excluir lançamentos',
        texto: 'Excluir ',
        trechos: [
          emNegrito(quantos(alvo.length)),
          const TextSpan(text: ', de '),
          emNegrito(reais(alvo.fold(0, (a, r) => a + r.valor))),
          TextSpan(
            text:
                '?${_comEstornos(partes)} Não há como desfazer.'
                '${alvo.any((r) => r.temNota) ? ' As notas não mudam: só saem de Pagamentos.' : ''}'
                '${fora(restantes, 'tem pagamento recebido', 'têm pagamento recebido')}',
          ),
        ],
        digitar: true,
        aoConfirmar: () => aplicar(
          'pagamentos.excluir_conta',
          partes,
          const {},
          alvo.length == 1 ? 'Lançamento excluído.' : '${alvo.length} lançamentos excluídos.',
        ),
      );
    }

    d = Dialogo(
      titulo: (_) => _tituloJanela(Icons.checklist, 'Editar lançamentos', 'lote'),
      largura: TamanhosPagamentos.janelaPendencias.largura,
      conteudo: (context) {
        final c = _contaAberta;
        if (c == null) return const SizedBox.shrink();
        final cores = Theme.of(context).colorScheme;
        final registros = c.registros;
        final sel = escolhidos();
        final recebidos = sel.where((r) => !podeExcluir(r)).length;
        return SizedBox(
          height: TamanhosPagamentos.alturaLote,
          child: col(
            [
              _clienteEConta(c),
              const Tx(
                'Marque os lançamentos. Excluir apaga de vez e só vale para o que não tem pagamento '
                'recebido; cancelar tira da cobrança e guarda o histórico.',
                idLayout: 'Pagamentos.lote.texto',
              ),
              Expanded(
                child: Ct(
                  borda: Border.all(color: cores.outlineVariant),
                  raio: BorderRadius.circular(10),
                  child: col(
                    [
                      Ct(
                        padding: _folgaDoLote,
                        child: Marcar(
                          valor: registros.isEmpty || sel.isEmpty
                              ? false
                              : sel.length == registros.length
                              ? true
                              : null,
                          tresEstados: true,
                          rotulo: 'Selecionar todos (${registros.length})',
                          desabilitado: enviando || registros.isEmpty,
                          aoMudar: (_) {
                            final todos = sel.length == registros.length;
                            marcados.clear();
                            if (!todos) marcados.addAll([for (final r in registros) r.chave]);
                            d.atualizar();
                          },
                          idLayout: 'Pagamentos.lote.todos',
                        ),
                      ),
                      divisor(altura: 1),
                      Expanded(
                        child: registros.isEmpty
                            ? Center(
                                child: Tx(
                                  'Nenhum lançamento nesta conta.',
                                  cor: cores.onSurfaceVariant,
                                  idLayout: 'Pagamentos.lote.vazio',
                                ),
                              )
                            : ListView.builder(
                                itemCount: registros.length,
                                itemBuilder: (context, i) => KeyedSubtree(
                                  key: ValueKey(registros[i].chave),
                                  child: _linhaDoLote(
                                    context,
                                    registros[i],
                                    marcado: marcados.contains(registros[i].chave),
                                    desabilitado: enviando,
                                    aoMudar: (v) {
                                      v
                                          ? marcados.add(registros[i].chave)
                                          : marcados.remove(registros[i].chave);
                                      d.atualizar();
                                    },
                                  ),
                                ),
                              ),
                      ),
                    ],
                    espaco: 0,
                    idLayout: 'Grupo.pagamentos.lote.lista',
                  ),
                ),
              ),
              Tx(
                [
                  sel.isEmpty
                      ? 'Nenhum marcado.'
                      : '${quantos(sel.length)}, ${reais(sel.fold(0, (a, r) => a + r.valor))}.',
                  if (recebidos > 0)
                    recebidos == 1
                        ? '1 tem pagamento recebido e não pode ser excluído.'
                        : '$recebidos têm pagamento recebido e não podem ser excluídos.',
                ].join(' '),
                cor: cores.onSurfaceVariant,
                idLayout: 'Pagamentos.lote.resumo',
              ),
            ],
            idLayout: 'Grupo.pagamentos.lote',
          ),
        );
      },
      acoes: (_) {
        final sel = escolhidos();
        final cancelaveis = [for (final r in sel) if (podeCancelar(r)) r];
        final excluiveis = [for (final r in sel) if (podeExcluir(r)) r];
        final semExcluir = enviando || excluiveis.isEmpty;
        return [
          Botao.texto(
            'Fechar',
            aoClicar: () => app.fecharEsta(d),
            idLayout: 'Pagamentos.lote.fechar',
          ),
          Botao.contorno(
            'Cancelar selecionados',
            icone: Icons.block,
            desabilitado: enviando || cancelaveis.isEmpty,
            aoClicar: () => cancelar(cancelaveis, sel.length - cancelaveis.length),
            idLayout: 'Pagamentos.lote.cancelar',
          ),
          Botao(
            'Excluir selecionados',
            icone: Icones.excluir,
            // Apagado, fica cinza como os outros botões, e não vermelho.
            cor: semExcluir ? null : Colors.white,
            fundo: semExcluir ? null : Colors.red.shade700,
            desabilitado: semExcluir,
            aoClicar: () => excluir(excluiveis, sel.length - excluiveis.length),
            idLayout: 'Pagamentos.lote.excluir',
          ),
        ];
      },
      aoFechar: () => _janelaDoLote = null,
      idLayout: 'Janela.pagamentos.lote',
    );
    registrar('Pagamentos: janela Editar lançamentos aberta (conta ${conta.id}).');
    _janelaDoLote = d;
    app.mostrarDialogo(d);
  }

  static const _folgaDoLote = EdgeInsets.fromLTRB(10, 4, 10 + Rolagem.larguraDaBarra, 4);

  Widget _linhaDoLote(
    BuildContext context,
    RegistroConta r, {
    required bool marcado,
    required bool desabilitado,
    required ValueChanged<bool> aoMudar,
  }) {
    final cores = Theme.of(context).colorScheme;
    return Ct(
      borda: Border(bottom: BorderSide(color: cores.outlineVariant)),
      child: LinhaClicavel(
        padding: _folgaDoLote,
        desabilitado: desabilitado,
        aoClicar: () {
          Trilha.acao(context, '${marcado ? 'desmarcou' : 'marcou'} ${r.nome}');
          aoMudar(!marcado);
        },
        idLayout: 'Pagamentos.lote.linha',
        child: lin(
          [
            Marcar(
              valor: marcado,
              desabilitado: desabilitado,
              dica: r.nome,
              aoMudar: (v) => aoMudar(v ?? false),
              idLayout: 'Pagamentos.lote.marcar',
            ),
            Expanded(
              child: col(
                [
                  Tx(
                    r.nome,
                    peso: FontWeight.w600,
                    linhas: 1,
                    corte: TextOverflow.ellipsis,
                    dica: r.nome,
                    idLayout: 'Pagamentos.lote.nome',
                  ),
                  Tx(
                    [
                      'Vence em ${dataIsoParaBr(r.vencimento)}',
                      if (r.recebido > 0) 'recebido: ${reais(r.recebido)}',
                    ].join('  ·  '),
                    tam: Letra.apoio,
                    cor: cores.onSurfaceVariant,
                    linhas: 1,
                    corte: TextOverflow.ellipsis,
                    idLayout: 'Pagamentos.lote.apoio',
                  ),
                ],
                espaco: 1,
                justa: true,
                idLayout: 'Grupo.pagamentos.lote.textos',
              ),
            ),
            Ct(
              largura: 104,
              alinhar: Alignment.centerRight,
              child: Tx(reais(r.valor), idLayout: 'Pagamentos.lote.valor'),
            ),
            Ct(
              largura: 96,
              alinhar: Alignment.center,
              child: _selo(r.situacao, r.rotulo),
            ),
          ],
          idLayout: 'Grupo.pagamentos.lote.linha',
        ),
      ),
    );
  }
}
