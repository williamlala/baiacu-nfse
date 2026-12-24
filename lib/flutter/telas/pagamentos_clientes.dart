part of 'pagamentos.dart';

/// Um cliente em Pagamentos. Sem documento, ele é reconhecido pelo nome.
typedef ClienteDePagamentos = ({String documento, String nome});

/// "Gerenciar clientes": busca um cliente e mostra tudo o que ele tem em Pagamentos (o que deve, o que pagou,
/// o crédito e as contas), com Nova conta, Gerenciar crédito (pagamentos_credito.dart) e o histórico dele.
extension ClientesDePagamentosDaTela on PagamentosState {
  void _abrirClientes() {
    late final Dialogo d;
    late final Suspensa lista;
    final clientes = <String, ClienteDePagamentos>{};
    var todos = const <ClienteDaLista>[];

    // O que a janela mostra do cliente escolhido (refeito quando ele ou os dados mudam).
    ClienteDePagamentos? cliente;
    var contas = const <ContaPagamento>[];
    var resumo = ResumoConta(const []);
    var credito = 0;
    PendenciasDoCliente? pendencias;

    void refazer() {
      final c = cliente = clientes[lista.valor];
      contas = [
        if (c != null) ...contasDoCliente(_visiveis, c.documento, c.nome),
      ]..sort((a, b) {
        final situacao = a.resumo.ordem.compareTo(b.resumo.ordem);
        if (situacao != 0) return situacao;
        final vencimento = a.resumo.vencimento.compareTo(b.resumo.vencimento);
        return vencimento != 0 ? vencimento : semAcento(a.nome).compareTo(semAcento(b.nome));
      });
      resumo = ResumoConta([for (final c in contas) ...c.lancamentos]);
      credito = c == null ? 0 : _creditoDe(c.documento, c.nome);
      pendencias = c == null
          ? null
          : _pendencias
                .where(
                  (p) => chaveDoCliente(p.tomador, p.cliente) == chaveDoCliente(c.documento, c.nome),
                )
                .firstOrNull;
      d.atualizar();
    }

    /// Os do cadastro e, depois, quem só está em Pagamentos (saiu do cadastro ou não tem documento).
    void juntar(List<Object?> cadastrados) {
      final novos = <ClienteDaLista>[];
      void incluir(String documento, String nome, String exibido) {
        final chave = chaveDoCliente(documento, nome);
        if (clientes.containsKey(chave)) return;
        clientes[chave] = (documento: documento, nome: nome);
        novos.add(clienteDaLista(chave, exibido));
      }

      void soDePagamentos(String documento, String nome) =>
          incluir(documento, nome, documento.isEmpty ? nome : '$nome - ${_docLegivel(documento)}');

      for (final t in cadastrados) {
        final m = t as Map;
        incluir(soDoc(m['documento'] as String), '${m['xNome'] ?? ''}', '${m['display'] ?? ''}');
      }
      for (final c in _contas) {
        soDePagamentos(c.tomador, c.cliente);
      }
      for (final c in _creditos.values) {
        soDePagamentos(c.tomador, c.cliente); // só tem crédito
      }
      todos = novos;
    }

    d = Dialogo(
      titulo: (_) =>
          _tituloJanela(Icons.manage_accounts_outlined, 'Gerenciar clientes', 'clientes'),
      largura: TamanhosPagamentos.janelaClientes.largura,
      conteudo: (context) {
        final cores = Theme.of(context).colorScheme;
        final c = cliente;
        return SizedBox(
          height: TamanhosPagamentos.alturaConta,
          child: col(
            [
              ListaSuspensa(
                estado: lista,
                rotulo: 'Cliente',
                largura: TamanhosEmitir.campoClienteTomador.largura!,
                editavel: true,
                filtrar: true,
                aoSelecionar: (_) {
                  refazer();
                  registrar('Gerenciar clientes: cliente escolhido (${contas.length} conta(s)).');
                },
                aoTexto: (texto) {
                  digitouCliente(lista, todos, texto);
                  if (clientes[lista.valor] != cliente) refazer(); // o nome mudou: não é mais ele
                },
                idLayout: 'Pagamentos.clientes.cliente',
              ),
              if (c == null)
                Expanded(
                  child: Center(
                    child: Tx(
                      'Escolha um cliente para ver as contas, o crédito e o histórico dele.',
                      cor: cores.onSurfaceVariant,
                      idLayout: 'Pagamentos.clientes.vazio',
                    ),
                  ),
                )
              else ...[
                _cartoesDoCliente(context, resumo, credito),
                Expanded(child: _contasDoCliente(context, contas, pendencias)),
              ],
            ],
            idLayout: 'Grupo.pagamentos.clientes',
          ),
        );
      },
      acaoEsquerda: (_) {
        final c = cliente;
        return lin(
          [
            Botao.contorno(
              'Nova conta',
              icone: Icones.incluir,
              desabilitado: c == null,
              aoClicar: () => _novaConta(c!),
              idLayout: 'Pagamentos.clientes.novaConta',
            ),
            Botao.contorno(
              'Gerenciar crédito',
              icone: Icones.credito,
              desabilitado: c == null,
              aoClicar: () => _abrirCredito(c!),
              idLayout: 'Pagamentos.clientes.credito',
            ),
            Botao.contorno(
              'Histórico',
              icone: Icones.historico,
              desabilitado: c == null,
              aoClicar: () => abrirHistorico(
                app,
                situa: _situaCliente(c!),
                filtro: {'tomador': c.documento, 'tomador_nome': c.nome},
                comConta: true,
              ),
              idLayout: 'Pagamentos.clientes.historico',
            ),
          ],
          justa: true,
          idLayout: 'Grupo.pagamentos.clientes.acoes',
        );
      },
      acoes: (_) => [
        Botao.texto(
          'Fechar',
          aoClicar: () => app.fecharEsta(d),
          idLayout: 'Pagamentos.clientes.fechar',
        ),
      ],
      aoFechar: () => _janelaDosClientes = _refazerCliente = null,
      idLayout: 'Janela.pagamentos.clientes',
    );
    lista = d.suspensa();
    juntar(const []);
    _janelaDosClientes = d;
    _refazerCliente = refazer;
    registrar('Pagamentos: janela Gerenciar clientes aberta.');
    app.mostrarDialogo(d);
    // O cadastro vem em segundo plano: a janela abre na hora, com quem já tem conta.
    unawaited(() async {
      try {
        final lidos = await chamar<List>('cadastro.list_tomadores', {'prestador': app.prestador});
        if (!d.aberto) return;
        clientes.clear();
        juntar(lidos);
      } catch (e) {
        if (!d.aberto) return;
        app.toast('Não foi possível ler os clientes: ${e is ErroNucleo ? e.msg : e}', erro: true);
      }
      filtrarClientes(lista, todos, lista.valor == null ? lista.texto ?? '' : '');
      lista.avisar();
      refazer();
      if (lista.valor != null) return;
      // Só agora, porque opções novas refazem o campo: um foco de antes ficaria sem o teclado.
      if (lista.foco.hasFocus) lista.foco.unfocus();
      app.focar(lista.foco);
    }());
  }

  Widget _cartoesDoCliente(BuildContext context, ResumoConta r, int credito) {
    final cores = Theme.of(context).colorScheme;
    return lin(
      [
        cartaoDeValor(
          context,
          'contaAberto',
          'Em aberto',
          reais(r.saldo),
          cores.primary,
          r.abertos == 0 ? 'Nada a receber' : 'Próximo: ${dataIsoParaBr(r.vencimento)}',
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
            final n => '$n vencimentos',
          },
        ),
        cartaoDeValor(
          context,
          'contaRecebido',
          'Recebido',
          reais(r.recebido),
          r.recebido > 0 ? corConfirmar : cores.onSurfaceVariant,
          'Em todas as contas',
        ),
        _cartaoDoCredito(context, credito),
      ],
      idLayout: 'Grupo.pagamentos.clientes.cartoes',
    );
  }

  /// As contas do cliente, com as PENDÊNCIAS dele na frente. O clique abre a conta por cima.
  Widget _contasDoCliente(
    BuildContext context,
    List<ContaPagamento> contas,
    PendenciasDoCliente? pendencias,
  ) {
    final cores = Theme.of(context).colorScheme;
    final antes = pendencias == null ? 0 : 1;
    Widget rotulo(String texto) => Tx(
      texto,
      tam: Letra.apoio,
      peso: FontWeight.w600,
      cor: cores.onSurfaceVariant,
      linhas: 1,
      idLayout: 'Pagamentos.clientes.coluna:$texto',
    );
    return Ct(
      borda: Border.all(color: cores.outlineVariant),
      raio: BorderRadius.circular(10),
      child: col(
        [
          Ct(
            padding: JanelasDePagamentos._folgaDaLinha.copyWith(top: 8, bottom: 8),
            child: _colunasDaConta(
              rotulo('Conta'),
              rotulo('Vencimento'),
              rotulo('Recebido'),
              rotulo('Em aberto'),
              rotulo('Situação'),
            ),
          ),
          divisor(altura: 1),
          Expanded(
            child: contas.length + antes == 0
                ? Center(
                    child: Tx(
                      'Este cliente ainda não tem conta de pagamento.',
                      cor: cores.onSurfaceVariant,
                      idLayout: 'Pagamentos.clientes.semContas',
                    ),
                  )
                : ListView.builder(
                    itemCount: contas.length + antes,
                    itemBuilder: (context, i) => i < antes
                        ? _linhaDePendencias(context, pendencias!)
                        : KeyedSubtree(
                            key: ValueKey(contas[i - antes].id),
                            child: _linhaDaConta(context, contas[i - antes]),
                          ),
                  ),
          ),
        ],
        espaco: 0,
        idLayout: 'Grupo.pagamentos.clientes.contas',
      ),
    );
  }

  Widget _colunasDaConta(
    Widget conta,
    Widget vencimento,
    Widget recebido,
    Widget aberto,
    Widget situacao,
  ) => lin(
    [
      Expanded(child: conta),
      Ct(largura: 84, alinhar: Alignment.center, child: vencimento),
      Ct(largura: 104, alinhar: Alignment.centerRight, child: recebido),
      Ct(largura: 104, alinhar: Alignment.centerRight, child: aberto),
      Ct(largura: 110, alinhar: Alignment.center, child: situacao),
    ],
    idLayout: 'Grupo.pagamentos.clientes.conta',
  );

  Widget _linhaClicavelDaConta(
    BuildContext context, {
    required String nome,
    required String apoio,
    required List<Widget> colunas,
    required String trilha,
    required VoidCallback aoAbrir,
    Color? cor,
    Color? corDoApoio,
  }) {
    final cores = Theme.of(context).colorScheme;
    return Ct(
      borda: Border(bottom: BorderSide(color: cores.outlineVariant)),
      child: LinhaClicavel(
        padding: JanelasDePagamentos._folgaDaLinha,
        aoClicar: () {
          Trilha.acao(context, trilha);
          aoAbrir();
        },
        idLayout: 'Pagamentos.clientes.linha',
        child: _colunasDaConta(
          col(
            [
              Tx(
                nome,
                peso: FontWeight.w600,
                cor: cor,
                linhas: 1,
                corte: TextOverflow.ellipsis,
                dica: nome,
                idLayout: 'Pagamentos.clientes.nome',
              ),
              Tx(
                apoio,
                tam: Letra.apoio,
                cor: corDoApoio ?? cores.onSurfaceVariant,
                linhas: 1,
                corte: TextOverflow.ellipsis,
                dica: apoio,
                idLayout: 'Pagamentos.clientes.apoio',
              ),
            ],
            espaco: 1,
            justa: true,
            idLayout: 'Grupo.pagamentos.clientes.nomes',
          ),
          colunas[0],
          colunas[1],
          colunas[2],
          colunas[3],
        ),
      ),
    );
  }

  Widget _linhaDaConta(BuildContext context, ContaPagamento c) {
    final cores = Theme.of(context).colorScheme;
    final r = c.resumo;
    return _linhaClicavelDaConta(
      context,
      nome: c.nome,
      cor: _corDaConta(c),
      corDoApoio: _corDaConta(c),
      apoio: !c.deServico
          ? ContaPagamento.deControle
          : c.servicoNome == c.nome
          ? 'Conta do serviço'
          : 'Serviço: ${c.servicoNome}',
      colunas: [
        Tx(
          r.vencimento.isEmpty ? '—' : dataIsoParaBr(r.vencimento),
          cor: r.situacao == 'vencida' ? cores.error : null,
          idLayout: 'Pagamentos.clientes.vencimento',
        ),
        Tx(reais(r.recebido), idLayout: 'Pagamentos.clientes.recebido'),
        Tx(
          reais(r.saldo),
          peso: r.saldo > 0 ? FontWeight.w600 : null,
          idLayout: 'Pagamentos.clientes.aberto',
        ),
        _selo(r.situacao, r.rotulo),
      ],
      trilha: 'abriu a conta "${c.nome}"',
      aoAbrir: () => _abrirConta(c),
    );
  }

  Widget _linhaDePendencias(BuildContext context, PendenciasDoCliente p) => _linhaClicavelDaConta(
    context,
    nome: PendenciasDoCliente.nome,
    apoio: 'Notas canceladas com pagamento vinculado',
    cor: corAviso,
    colunas: [
      const Tx('—', idLayout: 'Pagamentos.clientes.vencimento'),
      Tx(reais(p.recebido), idLayout: 'Pagamentos.clientes.recebido'),
      const Tx('—', idLayout: 'Pagamentos.clientes.aberto'),
      _selo('pendencia', p.rotulo),
    ],
    trilha: 'abriu as PENDÊNCIAS de "${p.cliente}"',
    aoAbrir: () => _abrirPendencias(p),
  );
}
