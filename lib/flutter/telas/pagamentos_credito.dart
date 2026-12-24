part of 'pagamentos.dart';

/// "Gerenciar crédito", aberta de Gerenciar clientes: o crédito de um cliente é um valor só, fora das contas.
/// Aqui se inclui e se desconta, com o histórico de tudo o que entrou e saiu.
extension CreditoDoClienteNaTela on PagamentosState {
  /// Quem é o cliente, como o núcleo pede.
  Map<String, Object?> _doCliente(ClienteDePagamentos c) => {
    'tomador': c.documento,
    'tomador_nome': c.nome,
    'homologacao': _ambiente == ambHomologacao,
  };

  String _situaCliente(ClienteDePagamentos c) => [
    'Cliente: ${c.nome}',
    if (c.documento.isNotEmpty) _docLegivel(c.documento),
  ].join('  •  ');

  /// O cartão do crédito, igual em todas as janelas do módulo.
  Widget _cartaoDoCredito(BuildContext context, int disponivel, [int reservado = 0]) =>
      cartaoDoCredito(context, 'contaCredito', disponivel, reservado: reservado);

  void _abrirCredito(ClienteDePagamentos cliente) {
    late final Dialogo d;
    final situa = _situaCliente(cliente);
    // Refeito quando os dados mudam, nunca no desenho.
    var disponivel = 0, reservado = 0;
    var movimentos = const <MovimentoDoCredito>[];

    void refazer() {
      final credito = _creditos[chaveDoCliente(cliente.documento, cliente.nome)];
      disponivel = credito?.disponivelEm(_ambiente) ?? 0;
      reservado = credito?.reservado[_ambiente] ?? 0;
      movimentos = credito?.movimentosEm(_ambiente) ?? const [];
      d.atualizar();
    }

    d = Dialogo(
      titulo: (_) => _tituloJanela(Icones.credito, 'Gerenciar crédito', 'credito'),
      largura: TamanhosPagamentos.janelaCredito.largura,
      conteudo: (context) {
        final cores = Theme.of(context).colorScheme;
        return SizedBox(
          height: TamanhosPagamentos.alturaConta,
          child: col(
            [
              _linhaQueSitua(situa, 'credito'),
              lin(
                [_cartaoDoCredito(context, disponivel, reservado)],
                idLayout: 'Grupo.pagamentos.credito.cartao',
              ),
              lin(
                [
                  Botao.contorno(
                    'Incluir crédito',
                    icone: Icones.incluir,
                    aoClicar: () => app.exigirPermissao(
                      'pagamentos.lancar',
                      () => _incluirCredito(cliente),
                    ),
                    idLayout: 'Pagamentos.credito.incluir',
                  ),
                  Botao.contorno(
                    'Descontar crédito',
                    icone: Icons.remove,
                    desabilitado: disponivel <= 0,
                    aoClicar: () => app.exigirPermissao(
                      'pagamentos.excluir',
                      () => _descontarCredito(cliente, disponivel),
                    ),
                    idLayout: 'Pagamentos.credito.descontar',
                  ),
                ],
                quebra: true,
                idLayout: 'Grupo.pagamentos.credito.botoes',
              ),
              Expanded(child: _historicoDoCredito(cores, movimentos)),
            ],
            idLayout: 'Grupo.pagamentos.credito',
          ),
        );
      },
      acoes: (_) => [
        Botao.texto(
          'Fechar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.credito.fechar',
        ),
      ],
      aoFechar: () => _refazerCredito = null,
      idLayout: 'Janela.pagamentos.credito',
    );
    _refazerCredito = refazer;
    refazer();
    registrar(
      'Pagamentos: janela Gerenciar crédito aberta (${reais(disponivel)}, ${movimentos.length} '
      'movimento(s)).',
    );
    app.mostrarDialogo(d);
  }

  Widget _colunasDoCredito(Widget quando, Widget texto, Widget valor, Widget saldo) => lin(
    [
      Ct(largura: 112, child: quando),
      Expanded(child: texto),
      Ct(largura: 104, alinhar: Alignment.centerRight, child: valor),
      Ct(largura: 104, alinhar: Alignment.centerRight, child: saldo),
    ],
    idLayout: 'Grupo.pagamentos.credito.movimento',
  );

  Widget _historicoDoCredito(ColorScheme cores, List<MovimentoDoCredito> movimentos) {
    Widget rotulo(String texto) => Tx(
      texto,
      tam: Letra.apoio,
      peso: FontWeight.w600,
      cor: cores.onSurfaceVariant,
      linhas: 1,
      idLayout: 'Pagamentos.credito.coluna:$texto',
    );
    return Ct(
      borda: Border.all(color: cores.outlineVariant),
      raio: BorderRadius.circular(10),
      child: col(
        [
          Ct(
            padding: JanelasDePagamentos._folgaDaLinha.copyWith(top: 8, bottom: 8),
            child: _colunasDoCredito(
              rotulo('Data'),
              rotulo('Histórico'),
              rotulo('Valor'),
              rotulo('Saldo'),
            ),
          ),
          divisor(altura: 1),
          Expanded(
            child: movimentos.isEmpty
                ? Center(
                    child: Tx(
                      'Este cliente ainda não teve crédito.',
                      cor: cores.onSurfaceVariant,
                      idLayout: 'Pagamentos.credito.vazio',
                    ),
                  )
                : ListView.builder(
                    itemCount: movimentos.length,
                    itemBuilder: (_, i) => KeyedSubtree(
                      key: ObjectKey(movimentos[i]),
                      child: _movimento(cores, movimentos[i]),
                    ),
                  ),
          ),
        ],
        espaco: 0,
        idLayout: 'Grupo.pagamentos.credito.historico',
      ),
    );
  }

  Widget _movimento(ColorScheme cores, MovimentoDoCredito m) {
    final entra = m.valor > 0;
    Widget apoio(String texto, String id) => Tx(
      texto,
      tam: Letra.apoio,
      cor: cores.onSurfaceVariant,
      idLayout: 'Pagamentos.credito.$id',
    );
    return Ct(
      borda: Border(bottom: BorderSide(color: cores.outlineVariant)),
      padding: JanelasDePagamentos._folgaDaLinha,
      child: _colunasDoCredito(
        apoio(m.quando.isEmpty ? '—' : diaEHora(m.quando), 'quando'),
        col(
          [
            Tx(m.titulo, peso: FontWeight.w600, idLayout: 'Pagamentos.credito.titulo'),
            if (m.operacao.isNotEmpty) apoio(m.operacao, 'operacao'),
            if (m.observacao.isNotEmpty) apoio(m.observacao, 'observacao'),
            if (m.quem.isNotEmpty) apoio('Por ${m.quem}', 'quem'),
          ],
          espaco: 1,
          justa: true,
          idLayout: 'Grupo.pagamentos.credito.textos',
        ),
        Tx(
          '${entra ? '+' : '−'} ${reais(m.valor.abs())}',
          peso: FontWeight.w600,
          cor: entra ? corConfirmar : cores.error,
          linhas: 1,
          idLayout: 'Pagamentos.credito.valor',
        ),
        Tx(reais(m.saldo), linhas: 1, idLayout: 'Pagamentos.credito.saldo'),
      ),
    );
  }

  /// "Incluir crédito": o que o cliente pagou antecipado soma ao crédito dele.
  void _incluirCredito(ClienteDePagamentos cliente) {
    late final Dialogo d;
    late final Suspensa ddForma;
    late final TextEditingController valor, pagoEm, identificador, obs;
    final atual = _creditoDe(cliente.documento, cliente.nome);
    var enviando = false;
    final erros = <String>{};

    void corrigiu(String campo) {
      if (erros.remove(campo)) d.atualizar();
    }

    Future<void> salvar() async {
      if (enviando) return;
      final centavos = centavosDoCampo(valor.text);
      final achados = [
        if (centavos <= 0) ('valor', 'Informe o valor.'),
        if (lerDataDoCampo(pagoEm.text) == null) ('data', 'Informe a data do pagamento.'),
      ];
      erros
        ..clear()
        ..addAll([for (final (campo, _) in achados) campo]);
      if (achados.isNotEmpty) {
        d.atualizar();
        app.toast(achados.first.$2, erro: true);
        return;
      }
      enviando = true;
      d.atualizar();
      final feito = await _executar('pagamentos.incluir_credito', {
        ..._doCliente(cliente),
        'de': atual,
        'valor': centavos,
        'data': dataIso(lerDataDoCampo(pagoEm.text)),
        'forma': ddForma.valor,
        'id_transacao': identificador.text.trim(),
        'observacao': obs.text.trim(),
      }, 'Crédito de ${reais(centavos)} incluído.');
      if (feito) {
        app.fecharEsta(d);
      } else {
        enviando = false;
        d.atualizar();
      }
    }

    void escolherData() => abrirDataPagamento(app, lerDataDoCampo(pagoEm.text), (dia) {
      pagoEm.text = dataBr(dia);
      erros.remove('data');
      d.atualizar();
    });

    final largura = TamanhosPagamentos.janelaLancamento.largura!;
    final situa = _situaCliente(cliente);
    d = Dialogo(
      titulo: (_) => _tituloJanela(Icones.credito, 'Incluir crédito', 'incluirCredito'),
      largura: largura,
      conteudo: (context) => col(
        [
          _linhaQueSitua(situa, 'incluirCredito'),
          Tx(
            'O que o cliente pagou antecipado soma ao crédito dele. Para usar, escolha a forma "Crédito de '
            'cliente" em Vincular pagamento ou ao dar baixa.',
            tam: Letra.apoio,
            cor: Theme.of(context).colorScheme.onSurfaceVariant,
            idLayout: 'Pagamentos.incluirCredito.explicacao',
          ),
          lin(
            [
              CampoTexto(
                controle: valor,
                rotulo: 'Valor (R\$)',
                dica: 'R\$ 0,00',
                mascara: brlDigitos,
                largura: TamanhosPagamentos.contaValor.largura,
                focoInicial: true,
                comErro: erros.contains('valor'),
                aoMudar: (_) => corrigiu('valor'),
                aoEnviar: (_) => unawaited(salvar()),
                idLayout: TamanhosPagamentos.contaValor.id,
              ),
              CampoTexto(
                controle: pagoEm,
                rotulo: 'Data do pagamento',
                somenteLeitura: true,
                largura: TamanhosPagamentos.contaVencimento.largura,
                aoTocar: escolherData,
                comErro: erros.contains('data'),
                sufixo: BotaoIcone(
                  Icones.calendario,
                  dica: 'Escolher a data do pagamento',
                  aoClicar: escolherData,
                  idLayout: 'Pagamentos.incluirCredito.botaoData',
                ),
                idLayout: TamanhosPagamentos.contaVencimento.id,
              ),
              ListaSuspensa(
                estado: ddForma,
                rotulo: 'Forma',
                largura: TamanhosPagamentos.lancamentoForma.largura!,
                buscar: false,
                idLayout: TamanhosPagamentos.lancamentoForma.id,
              ),
            ],
            quebra: true,
            idLayout: 'Grupo.pagamentos.incluirCredito.valores',
          ),
          CampoTexto(
            controle: identificador,
            rotulo: 'Identificador da transação (opcional)',
            dica: 'Ex.: o código do Pix',
            largura: largura,
            maximo: 35,
            ocultarContador: true,
            idLayout: 'Pagamentos.incluirCredito.identificador',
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
            idLayout: 'Pagamentos.incluirCredito.observacao',
          ),
        ],
        justa: true,
        idLayout: 'Grupo.pagamentos.incluirCredito',
      ),
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.incluirCredito.cancelar',
        ),
        Botao(
          'Incluir',
          icone: Icones.confirmar,
          desabilitado: enviando,
          aoClicar: salvar,
          idLayout: 'Pagamentos.incluirCredito.confirmar',
        ),
      ],
      idLayout: 'Janela.pagamentos.incluirCredito',
    );
    ddForma = d.suspensa(valor: 'pix', opcoes: opcoesDeForma(null)); // crédito não paga crédito
    valor = d.texto();
    pagoEm = d.texto(dataBr(DateUtils.dateOnly(DateTime.now())));
    identificador = d.texto();
    obs = d.texto();
    app.mostrarDialogo(d);
  }

  /// "Descontar crédito": tira uma parte do crédito, ou ele todo. Nunca soma nem passa do que ele tem. [atual]:
  /// o valor que a pessoa está vendo.
  void _descontarCredito(ClienteDePagamentos cliente, int atual) {
    late final Dialogo d;
    late final Suspensa ddForma;
    late final TextEditingController valor, identificador, motivo;
    var enviando = false;
    final erros = <String>{};

    void corrigiu(String campo) {
      if (erros.remove(campo)) d.atualizar();
    }

    Future<void> salvar() async {
      if (enviando) return;
      final centavos = centavosDoCampo(valor.text);
      final achados = [
        if (centavos <= 0)
          ('valor', 'Informe o valor a descontar.')
        else if (centavos > atual)
          ('valor', semCredito(atual)),
        if (motivo.text.trim().length < 3) ('motivo', 'Informe o motivo.'),
      ];
      erros
        ..clear()
        ..addAll([for (final (campo, _) in achados) campo]);
      if (achados.isNotEmpty) {
        d.atualizar();
        registrar('Descontar crédito: recusado na tela: ${achados.first.$2} (${erros.join(', ')}).');
        app.toast(achados.first.$2, erro: true);
        return;
      }
      enviando = true;
      d.atualizar();
      final feito = await _executar('pagamentos.descontar_credito', {
        ..._doCliente(cliente),
        'de': atual,
        'valor': centavos,
        'forma': ddForma.valor,
        'id_transacao': identificador.text.trim(),
        'motivo': motivo.text.trim(),
      }, 'Crédito de ${reais(centavos)} descontado. Saldo: ${reais(atual - centavos)}.');
      if (feito) {
        app.fecharEsta(d);
      } else {
        enviando = false;
        d.atualizar();
      }
    }

    final largura = TamanhosPagamentos.janelaLancamento.largura!;
    final situa = _situaCliente(cliente);
    d = Dialogo(
      titulo: (_) => _tituloJanela(Icones.credito, 'Descontar crédito', 'descontarCredito'),
      largura: largura,
      conteudo: (context) {
        final cores = Theme.of(context).colorScheme;
        final centavos = centavosDoCampo(valor.text);
        final passa = centavos > atual;
        Widget nota(String texto, String id, {Color? cor}) => Tx(
          texto,
          tam: Letra.apoio,
          cor: cor ?? cores.onSurfaceVariant,
          idLayout: 'Pagamentos.descontarCredito.$id',
        );
        return col(
          [
            _linhaQueSitua(situa, 'descontarCredito'),

            lin(
              [
                CampoTexto(
                  controle: valor,
                  rotulo: 'Valor (R\$)',
                  dica: 'R\$ 0,00',
                  mascara: brlDigitos,
                  largura: TamanhosPagamentos.contaValor.largura,
                  focoInicial: true,
                  desabilitado: enviando,
                  comErro: erros.contains('valor') || passa,
                  aoMudar: (_) {
                    erros.remove('valor');
                    d.atualizar(); // o saldo que fica acompanha o valor
                  },
                  aoEnviar: (_) => unawaited(salvar()),
                  idLayout: TamanhosPagamentos.contaValor.id,
                ),
                ListaSuspensa(
                  estado: ddForma,
                  rotulo: 'Forma',
                  largura: TamanhosPagamentos.lancamentoForma.largura!,
                  buscar: false,
                  desabilitado: enviando,
                  idLayout: TamanhosPagamentos.lancamentoForma.id,
                ),
              ],
              quebra: true,
              idLayout: 'Grupo.pagamentos.descontarCredito.valores',
            ),
            passa
                ? nota(semCredito(atual), 'saldo', cor: cores.error)
                : nota(
                    'Crédito: ${reais(atual)}. '
                    '${centavos > 0 ? 'Depois do desconto: ${reais(atual - centavos)}.' : ''}',
                    'saldo',
                  ),
            CampoTexto(
              controle: identificador,
              rotulo: 'Identificador da transação (opcional)',
              dica: 'Ex.: o código do Pix',
              largura: largura,
              maximo: 35,
              ocultarContador: true,
              desabilitado: enviando,
              idLayout: 'Pagamentos.descontarCredito.identificador',
            ),
            CampoTexto(
              controle: motivo,
              rotulo: 'Motivo',
              largura: largura,
              maximo: 255,
              ocultarContador: true,
              desabilitado: enviando,
              comErro: erros.contains('motivo'),
              aoMudar: (_) => corrigiu('motivo'),
              aoEnviar: (_) => unawaited(salvar()),
              idLayout: 'Pagamentos.descontarCredito.motivo',
            ),
          ],
          justa: true,
          idLayout: 'Grupo.pagamentos.descontarCredito',
        );
      },
      acoes: (_) => [
        Botao.texto(
          'Cancelar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.descontarCredito.cancelar',
        ),
        Botao(
          'Descontar',
          icone: Icones.confirmar,
          desabilitado: enviando,
          aoClicar: salvar,
          idLayout: 'Pagamentos.descontarCredito.confirmar',
        ),
      ],
      idLayout: 'Janela.pagamentos.descontarCredito',
    );
    ddForma = d.suspensa(
      valor: formaAjuste.$1,
      opcoes: [Opcao(formaAjuste.$1, formaAjuste.$2), ...opcoesDeForma(null)],
    );
    valor = d.texto();
    identificador = d.texto();
    motivo = d.texto();
    registrar('Descontar crédito: janela aberta (${reais(atual)} de crédito).');
    app.mostrarDialogo(d);
  }
}
