/// Janela "Adicionar prestador" e as peças de documento/busca que outros cadastros usam.
library;

import 'dart:async';

import 'package:flutter/material.dart';

import '../kit/arquivos.dart';
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/svg_suave.dart';
import '../editor_layout.dart';
import 'app.dart';

const extensoesCertificadoA1 = ['pfx', 'p12', 'pkcs12'];

/// A escolha é vinculada à impressão digital. O núcleo confere novamente o arquivo ao salvar.
Future<Map?> escolherIdentidadeA1(
  App app,
  String caminho,
  String senha, {
  required bool Function() aindaVale,
}) async {
  final dados = await chamar<List>('cadastro.inspect_certificate', {
    'caminho': caminho,
    'senha': senha,
    'identidades': true,
  });
  if (!aindaVale()) return null;
  final identidades = dados.cast<Map>();
  if (identidades.length == 1) return identidades.single;
  final porImpressao = {for (final i in identidades) i['sha256'] as String: i};
  late final Suspensa estado;
  final resposta = Completer<Map?>();
  late final Dialogo d;
  Map? selecionada() => porImpressao[estado.valor];
  void responder(Map? valor) {
    if (!resposta.isCompleted) resposta.complete(valor);
  }

  String data(Map i, String chave) {
    final v = DateTime.tryParse('${i[chave]}')?.toLocal();
    if (v == null) return '—';
    return '${v.day.toString().padLeft(2, '0')}/${v.month.toString().padLeft(2, '0')}/${v.year}';
  }

  // O nome do titular ICP-Brasil termina com ":<documento>", que o cartão mostra à parte.
  String nome(Map i) => '${i['titular'] ?? i['sujeito'] ?? 'Certificado'}'
      .replaceFirst(RegExp(r':[0-9A-Za-z]{11,14}$'), '');

  // SHA-256 em dois blocos de 32 caracteres: cabe no cartão sem cortar.
  String impressao(Map i) {
    final s = '${i['sha256']}';
    return s.length == 64 ? '${s.substring(0, 32)}\n${s.substring(32)}' : s;
  }

  String chave(Map i) {
    final bits = (i['bits'] as num?)?.toInt() ?? 0;
    return bits > 0 ? '${i['algoritmo']} · $bits bits' : '${i['algoritmo']}';
  }

  d = Dialogo(
    largura: 480,
    titulo: (_) => textoTitulo('Selecionar certificado'),
    idLayout: 'Janela.certificado.identidade',
    conteudo: (context) {
      final cores = Theme.of(context).colorScheme;
      final i = selecionada();

      Widget linha(String id, String rotulo, String valor, {Color? cor, String? fonte}) => lin(
        [
          Tx(
            rotulo,
            cor: cores.onSurfaceVariant,
            largura: TamanhosIdentidadeA1.rotulo.largura,
            idLayout: 'TamanhosIdentidadeA1.rotulo.$id',
          ),
          Expanded(
            child: Tx(
              valor,
              cor: cor,
              fonte: fonte,
              selecionavel: true,
              idLayout: 'Texto.certificado.identidade.$id',
            ),
          ),
        ],
        espaco: 8,
        cruzado: CrossAxisAlignment.start,
        idLayout: 'Grupo.certificado.identidade.$id',
      );

      // Faixa colorida com ícone: motivo da recusa (erro) ou aviso (laranja).
      Widget faixa(String id, IconData icone, Color fundo, Color cor, String titulo, String texto) => Ct(
        cor: fundo,
        raio: BorderRadius.circular(10),
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
        largura: TamanhosIdentidadeA1.detalhe.largura,
        idLayout: 'Faixa.certificado.identidade.$id',
        child: lin(
          [
            Ico(icone, tamanho: 18, cor: cor, idLayout: 'Icone.certificado.identidade.$id'),
            Expanded(
              child: col(
                [
                  Tx(titulo, peso: FontWeight.w600, cor: cor, idLayout: 'Texto.certificado.identidade.$id.titulo'),
                  Tx(texto, cor: cor, selecionavel: true, idLayout: 'Texto.certificado.identidade.$id.texto'),
                ],
                espaco: 2,
                justa: true,
                idLayout: 'Grupo.certificado.identidade.$id.textos',
              ),
            ),
          ],
          espaco: 10,
          cruzado: CrossAxisAlignment.start,
          idLayout: 'Grupo.certificado.identidade.$id',
        ),
      );

      final valido = i?['situacao'] == 'Dentro da validade';
      final (icone, corIcone) = i?['apto'] != true
          ? (Icons.gpp_bad_outlined, cores.error)
          : i?['aviso'] is String
          ? (Icons.gpp_maybe_outlined, corAviso)
          : (Icons.verified_user_outlined, Colors.green.shade600);
      return col([
        ListaSuspensa(
          estado: estado,
          rotulo: 'Identidades no arquivo',
          largura: TamanhosIdentidadeA1.seletor.largura!,
          altura: TamanhosIdentidadeA1.seletor.altura,
          aoSelecionar: (_) => d.atualizar(),
          idLayout: 'TamanhosIdentidadeA1.seletor',
        ),
        if (i == null)
          Tx(
            'O arquivo tem ${identidades.length} certificados. Escolha um para ver os dados.',
            tam: Letra.apoio,
            cor: cores.onSurfaceVariant,
            largura: TamanhosIdentidadeA1.detalhe.largura,
            idLayout: 'TamanhosIdentidadeA1.instrucao',
          )
        else ...[
          Ct(
            cor: cores.surface,
            raio: BorderRadius.circular(10),
            borda: Border.all(color: cores.outlineVariant),
            padding: const EdgeInsets.all(14),
            largura: TamanhosIdentidadeA1.detalhe.largura,
            idLayout: 'TamanhosIdentidadeA1.detalhe',
            child: col(
              [
                lin(
                  [
                    Ico(icone, tamanho: 22, cor: corIcone, idLayout: 'Icone.certificado.identidade.situacao'),
                    Expanded(
                      child: col(
                        [
                          Tx(
                            nome(i),
                            tam: Letra.subtitulo,
                            peso: FontWeight.w600,
                            selecionavel: true,
                            idLayout: 'Texto.certificado.identidade.nome',
                          ),
                          Tx(
                            '${i['tipo'] ?? 'Certificado digital'}',
                            tam: Letra.apoio,
                            cor: cores.onSurfaceVariant,
                            idLayout: 'Texto.certificado.identidade.tipo',
                          ),
                        ],
                        espaco: 2,
                        justa: true,
                        idLayout: 'Grupo.certificado.identidade.cabecalho.textos',
                      ),
                    ),
                  ],
                  espaco: 10,
                  idLayout: 'Grupo.certificado.identidade.cabecalho',
                ),
                Ct(altura: 1, cor: cores.outlineVariant, idLayout: 'Linha.certificado.identidade.divisor'),
                col(
                  [
                    linha('documento', 'Documento', formatarDocumento('${i['documento']}')),
                    linha(
                      'validade',
                      'Validade',
                      '${data(i, 'validade_inicio')} a ${data(i, 'validade_fim')}'
                          '${valido ? '' : ' · ${'${i['situacao']}'.toLowerCase()}'}',
                      cor: valido ? Colors.green.shade700 : cores.error,
                    ),
                    linha('certificadora', 'Certificadora', '${i['certificadora'] ?? 'Não informada'}'),
                    linha('chave', 'Chave', chave(i)),
                    linha('serie', 'Série', '${i['serie']}'),
                    linha('sha256', 'SHA-256', impressao(i), fonte: 'Consolas'),
                  ],
                  espaco: 6,
                  justa: true,
                  idLayout: 'Grupo.certificado.identidade.dados',
                ),
              ],
              espaco: 12,
              justa: true,
              idLayout: 'Grupo.certificado.identidade.cartao',
            ),
          ),
          if (i['impedimento'] is String)
            faixa('impedimento', Icons.block, cores.errorContainer, cores.onErrorContainer,
                'Não pode ser usado', '${i['impedimento']}')
          else if (i['aviso'] is String)
            faixa('aviso', Icons.warning_amber_rounded, corAviso.withValues(alpha: 0.10), corAviso,
                'Atenção', '${i['aviso']}'),
        ],
      ], espaco: 12, justa: true, idLayout: 'Grupo.certificado.identidade');
    },
    acoes: (_) => [
      Botao.texto(
        'Cancelar',
        aoClicar: () => app.fecharEsta(d),
        altura: TamanhosIdentidadeA1.botao.altura,
        idLayout: 'TamanhosIdentidadeA1.botao.cancelar',
      ),
      Botao(
        'Usar certificado',
        desabilitado: selecionada()?['apto'] != true,
        aoClicar: selecionada()?['apto'] == true
            ? () {
                responder(selecionada());
                app.fecharEsta(d);
              }
            : null,
        altura: TamanhosIdentidadeA1.botao.altura,
        idLayout: 'TamanhosIdentidadeA1.botao.usar',
      ),
    ],
    aoFechar: () => responder(null),
  );
  // Nome e validade bastam para distinguir; documento, série e impressão ficam no cartão.
  estado = d.suspensa(opcoes: [
    for (final i in identidades)
      Opcao(
        i['sha256'] as String,
        '${nome(i)} · até ${data(i, 'validade_fim')}'
        '${i['apto'] == true ? '' : ' · não pode ser usado'}',
      ),
  ]);
  app.mostrarDialogo(d);
  return resposta.future;
}

/// Botão de busca com ícone próprio (CNPJ / CEP): fundo leve no hover + mãozinha.
class BotaoBusca extends StatefulWidget {
  const BotaoBusca(
    this.texto,
    this.svg,
    this.aoClicar, {
    super.key,
    this.idLayout,
    this.inerte = false,
    this.largura = 40,
    this.altura = 40,
  });
  final String texto;
  final String svg;
  final VoidCallback aoClicar;
  final double? largura;
  final double? altura;

  /// Apagado, sem clique e sem mãozinha.
  final bool inerte;

  final String? idLayout;

  @override
  State<BotaoBusca> createState() => _BotaoBuscaState();
}

class _BotaoBuscaState extends State<BotaoBusca> {
  bool _dentro = false;

  @override
  Widget build(BuildContext context) => Opacity(
    opacity: (widget.inerte || travado(context)) ? 0.45 : 1.0,
    child: _botao(context),
  );

  Widget _botao(BuildContext context) => alvoLayout(
    context,
    Gesto(
      cursor: (widget.inerte || travado(context))
          ? SystemMouseCursors.basic
          : SystemMouseCursors.click,
      aoTocar: (widget.inerte || travado(context)) ? null : widget.aoClicar,
      // Só ícone: sem isto a trilha registrava "clique em um controle sem texto".
      trilha: widget.texto,
      child: Ct(
        largura:
            ajusteLayout(context, widget.idLayout).largura ?? widget.largura,
        altura: ajusteLayout(context, widget.idLayout).altura ?? widget.altura,
        raio: BorderRadius.circular(8),
        alinhar: Alignment.center,
        cor: _dentro ? Colors.indigo.shade100 : Colors.transparent,
        dica: widget.texto,
        desabilitado: widget.inerte,
        animar: const Duration(milliseconds: 120),
        curva: Curves.easeOut,
        aoPairar: (dentro) => setState(() => _dentro = dentro),
        child: IconeSvgSuave('assets/images/${widget.svg}'),
      ),
    ),
    id: widget.idLayout,
    nome: widget.texto,
  );
}

/// O que o tipo de documento aceita: CPF = 11 dígitos; CNPJ = 14 posições (dígitos ou, no
/// CNPJ alfanumérico, letras nas 12 primeiras).
String mascaraDocumento(String valor, String? tipo) => ja<String>(
  'texto.mascara_documento',
  {'valor': valor, 'tipo_doc': (tipo == null || tipo.isEmpty) ? 'CNPJ' : tipo},
);

const tiposDocumento = [Opcao('CNPJ', 'CNPJ'), Opcao('CPF', 'CPF')];

/// O nome do titular no sujeito do certificado: o CN do ICP-Brasil é "NOME:DOCUMENTO".
String nomeDoSujeito(String sujeito) {
  for (final parte in sujeito.split(',')) {
    final p = parte.trim();
    if (p.toUpperCase().startsWith('CN=')) {
      return p.substring(3).split(':').first.trim();
    }
  }
  return '';
}

/// Consulta o CNPJ na base pública da Receita e completa o cadastro do prestador: o núcleo
/// preenche só os campos vazios e põe o regime do Simples que a Receita informa. Devolve
/// `form` (o cadastro completado), `mensagem` (para o aviso) e `resumo` (uma linha).
Future<Map> completarPeloCnpj(
  String cnpj,
  Map<String, Object?> form, {
  required String origem,
}) async {
  final dados = await chamar<Map>('consulta.cnpj', {
    'cnpj': cnpj,
    'origem': origem,
  });
  return chamar<Map>('cadastro.preencher_prestador', {
    'form': form,
    'dados': dados,
  });
}

void abrirNovoPrestador(App app) {
  if (!app.temPermissao('prestadores')) {
    app.exigirPermissao('prestadores', () => abrirNovoPrestador(app));
    return;
  }
  late final Dialogo d;
  late final Suspensa tipo;
  late final TextEditingController doc, nome, senhaCert;
  var caminhoCert = '';
  var procurador = false;
  String? impressaoCert;
  var lendoCertificado = false;
  var salvando = false;
  // Cadastro completado pela consulta do CNPJ (vai junto na criação) e para qual documento.
  Map<String, Object?>? completado;
  var completadoDoc = '';
  var resumoReceita = '';
  String? documentoDoNomeAutomatico;
  var buscando = false;

  bool completadoVale() =>
      completado != null &&
      tipo.valor == 'CNPJ' &&
      completadoDoc == soDoc(doc.text);

  void mudouDocumento() {
    final documento = soDoc(doc.text);
    if (documentoDoNomeAutomatico != null &&
        documentoDoNomeAutomatico != documento) {
      documentoDoNomeAutomatico = null;
      nome.clear();
    }
    if (completado != null &&
        (tipo.valor != 'CNPJ' || completadoDoc != documento)) {
      completado = null;
      resumoReceita = '';
      d.atualizar();
    }
  }

  String dicaCert() => procurador
      ? 'Certificado de quem tem procuração eletrônica do prestador na Receita '
            '(ex.: imobiliária, contador) ou do responsável legal (e-CPF). A nota sai '
            'com os dados do prestador; a SEFIN confere a procuração no envio.'
      : (tipo.valor ?? 'CNPJ') == 'CPF'
      ? 'Para CPF é necessário um certificado de PESSOA FÍSICA (e-CPF) '
            'do MESMO CPF — o sistema confere o documento do certificado.'
      : 'O certificado (e-CNPJ A1) deve ser do MESMO CNPJ informado — '
            'o sistema confere o documento do certificado.';

  /// `automatico`: veio da leitura do certificado; sem a permissão ou sem CNPJ, não pergunta nada.
  void buscar({bool automatico = false}) {
    if (!app.temPermissao('prestadores.consulta')) {
      if (!automatico) app.exigirPermissao('prestadores.consulta', buscar);
      return;
    }
    final numero = soDoc(doc.text);
    if ((tipo.valor ?? 'CNPJ') != 'CNPJ' || numero.length != 14) {
      if (!automatico) {
        app.toast('Informe um CNPJ (14 caracteres) para buscar.', erro: true);
      }
      return;
    }
    if (buscando) return;
    buscando = true;
    final nomeAntes = nome.text.trim();
    app.toast('Consultando CNPJ…');
    app.emSegundoPlano(() async {
      Map r;
      try {
        r = await completarPeloCnpj(numero, {
          'tipo_doc': 'CNPJ',
          'documento': numero,
          'opSimpNac': '',
          'xNome': nomeAntes.toUpperCase(),
        }, origem: 'prestadores');
      } catch (e) {
        app.toast('Falha ao consultar CNPJ: $e', erro: true);
        return;
      } finally {
        buscando = false;
      }
      // a janela fechou ou o documento mudou enquanto a consulta andava
      if (!d.aberto || tipo.valor != 'CNPJ' || soDoc(doc.text) != numero) {
        return;
      }
      final f = Map<String, Object?>.from(r['form'] as Map);
      completado = f;
      completadoDoc = numero;
      resumoReceita = (r['resumo'] as String?) ?? '';
      final x = (f['xNome'] as String?) ?? '';
      // só se o nome continua como estava (vazio) quando a consulta saiu
      if (nomeAntes.isEmpty && nome.text.trim().isEmpty && x.isNotEmpty) {
        nome.text = x;
        documentoDoNomeAutomatico = numero;
      }
      app.toast((r['mensagem'] as String?) ?? 'Dados preenchidos pelo CNPJ.');
      d.atualizar();
    });
  }

  /// Lê o .pfx com a senha: o documento e o nome do titular preenchem os campos vazios, e um
  /// e-CNPJ já busca o resto na Receita.
  Future<void> lerCertificado() async {
    if (caminhoCert.isEmpty) {
      app.toast('Selecione o certificado A1 do prestador.', erro: true);
      return;
    }
    if (lendoCertificado) return;
    final caminhoLido = caminhoCert;
    final senhaLida = senhaCert.text;
    final eraProcurador = procurador;
    bool leituraAtual() => app.viva &&
        d.aberto &&
        caminhoCert == caminhoLido &&
        senhaCert.text == senhaLida &&
        procurador == eraProcurador;
    Map? lido;
    lendoCertificado = true;
    try {
      lido = await escolherIdentidadeA1(
        app, caminhoLido, senhaLida, aindaVale: leituraAtual,
      );
    } catch (e) {
      if (leituraAtual()) app.toast('$e', erro: true);
      return;
    } finally {
      lendoCertificado = false;
    }
    if (lido == null || !leituraAtual()) return;
    final docCert = soDoc('${lido['documento']}');
    final titular = nomeDoSujeito('${lido['sujeito']}');
    // Chave fora do perfil, vencido, sem uso para assinar ou autenticar: o núcleo diz o motivo.
    final impedimento = lido['apto'] == true
        ? null
        : (lido['impedimento'] as String?) ??
            'Para emitir pelo Baiacu, use uma chave RSA compatível.';
    impressaoCert = impedimento == null ? lido['sha256'] as String? : null;
    void avisarImpedimento() => app.toast(impedimento!, erro: true);
    if (impedimento != null && (procurador || docCert.isEmpty)) {
      avisarImpedimento();
      return;
    }
    if (procurador) {
      app.toast(
        'Certificado de procurador${titular.isEmpty ? '' : ' ($titular)'}: informe o documento do prestador e busque o CNPJ.',
      );
      return;
    }
    if (docCert.isEmpty) {
      app.toast(
        'Não foi possível identificar o CPF/CNPJ do titular deste certificado.',
        erro: true,
      );
      return;
    }
    final atual = soDoc(doc.text);
    // e-CNPJ da matriz serve para a filial: o CNPJ digitado com a mesma raiz fica
    final mesmaRaiz =
        atual.length == 14 &&
        docCert.length == 14 &&
        atual.substring(0, 8) == docCert.substring(0, 8);
    if (atual.isNotEmpty && atual != docCert && !mesmaRaiz) {
      app.toast(
        'O certificado é do documento ${formatarDocumento(docCert)}, diferente do informado.',
        erro: true,
      );
      return;
    }
    if (atual.isEmpty) {
      tipo.por(docCert.length == 11 ? 'CPF' : 'CNPJ');
      doc.text = mascaraDocumento(docCert, tipo.valor);
    }
    // O titular da matriz pode assinar pela filial. O nome da filial vem da consulta dela.
    if ((atual.isEmpty || atual == docCert) &&
        (nome.text.trim().isEmpty || documentoDoNomeAutomatico == docCert) &&
        titular.isNotEmpty) {
      nome.text = titular.toUpperCase();
      documentoDoNomeAutomatico = docCert;
    }
    d.atualizar();
    if (impedimento != null) {
      avisarImpedimento();
      return;
    }
    app.toast(
      lido['aviso'] is String
          ? 'Certificado lido. ${lido['aviso']}'
          : 'Certificado lido.',
    );
    if ((tipo.valor ?? 'CNPJ') == 'CNPJ') buscar(automatico: true);
  }

  Future<void> escolherCert() async {
    if (!await app.autorizarAcao('prestadores.adicionar')) return;
    String? caminho;
    try {
      caminho = await escolherArquivo(
        titulo: 'Selecionar certificado A1 do prestador',
        extensoes: extensoesCertificadoA1,
      );
    } catch (e) {
      app.toast('Não foi possível abrir o diálogo: $e', erro: true);
      return;
    }
    if (caminho != null) {
      impressaoCert = null;
      caminhoCert = caminho;
      d.atualizar();
    }
  }

  Future<void> criar() async {
    if (!await app.autorizarAcao('prestadores.adicionar')) return;
    if (caminhoCert.isEmpty) {
      app.toast('Selecione o certificado A1 do prestador.', erro: true);
      return;
    }
    final caminho = caminhoCert;
    final senha = senhaCert.text;
    final eraProcurador = procurador;
    final documento = doc.text;
    final tipoDoc = tipo.valor ?? 'CNPJ';
    bool aindaVale() => app.viva && d.aberto && caminhoCert == caminho &&
        senhaCert.text == senha && procurador == eraProcurador &&
        doc.text == documento && (tipo.valor ?? 'CNPJ') == tipoDoc;
    String criado;
    try {
      if (impressaoCert == null) {
        final i = await escolherIdentidadeA1(app, caminho, senha, aindaVale: aindaVale);
        if (i == null || !aindaVale()) return;
        if (i['apto'] != true) {
          app.toast(
            (i['impedimento'] as String?) ??
                'Para emitir pelo Baiacu, use uma chave RSA compatível.',
            erro: true,
          );
          return;
        }
        impressaoCert = i['sha256'] as String;
      }
      criado = await chamar<String>(
        'cadastro.create_prestador_com_certificado',
        {
          'documento': documento,
          'xNome': nome.text.toUpperCase(),
          'tipo_doc': tipoDoc,
          'caminho': caminho,
          'senha': senha,
          if (impressaoCert != null) 'sha256': impressaoCert,
          'procurador': eraProcurador,
          // nome, contatos, município e regime trazidos pela consulta do CNPJ
          if (completadoVale())
            'form': {...completado!, 'xNome': nome.text.toUpperCase()},
        },
      );
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    }
    registrar(
      'Prestador criado: ${formatarDocumento(criado)} ($tipoDoc) já com certificado'
      '${procurador ? ' (marcado como de procurador)' : ''}',
    );
    if (!app.master && app.temPermissao('usuarios.prestadores')) {
      final por = app.autorizadorDaAcao('usuarios.prestadores');
      if (por != null) {
        try {
          await chamar<Object?>('usuarios.vincular_prestador', {
            'usuario_id': app.usuario.id,
            'prestador': criado,
            'por': por.paraJson(),
          });
        } catch (e) {
          app.toast('Prestador criado. Não foi possível vincular seu usuário: $e', erro: true);
        }
      }
    }
    if (!app.viva || !d.aberto) return;
    await app.recarregarPrestadores();
    if (!app.viva || !d.aberto) return;
    final podeOperar = app.ddPrestador.opcoes.any((o) => o.chave == criado);
    app.fecharEsta(d);
    if (podeOperar) await app.trocarPrestador(criado);
    if (!app.viva) return;
    app.toast(
      podeOperar
          ? (completadoVale()
                ? 'Prestador criado com certificado e com os dados da Receita. Confira em Configurações.'
                : 'Prestador criado com certificado. Confira os dados em Configurações.')
          : 'Prestador criado com certificado. É preciso liberar o vínculo para operá-lo.',
    );
  }

  Future<void> salvar() async {
    if (salvando || lendoCertificado) return;
    salvando = true;
    try {
      await criar();
    } finally {
      salvando = false;
    }
  }

  d = Dialogo(
    titulo: (_) => textoTitulo('Adicionar prestador'),
    largura: 560,
    conteudo: (_) => col(
      [
        lin(
          [
            ListaSuspensa(
              estado: tipo,
              rotulo: 'Tipo',
              largura: TamanhosPrestadores.campoTipo.largura!,
              aoSelecionar: (_) {
                doc.text = mascaraDocumento(doc.text, tipo.valor);
                mudouDocumento();
                d.atualizar();
              },
              altura: TamanhosPrestadores.campoTipo.altura,
              idLayout: 'TamanhosPrestadores.campoTipo',
            ),
            CampoTexto(
              controle: doc,
              rotulo: 'Documento',
              largura: TamanhosPrestadores.campoDocumento.largura,
              mascara: (s) => mascaraDocumento(s, tipo.valor),
              // outro documento: os dados da consulta anterior não valem mais (nem se o
              // mesmo CNPJ voltar: o resumo sumiu, então nada dele vai junto na criação)
              aoMudar: (_) => mudouDocumento(),
              altura: TamanhosPrestadores.campoDocumento.altura,
              idLayout: 'TamanhosPrestadores.campoDocumento',
            ),
            // CPF não tem consulta pública: o botão só existe para CNPJ.
            if ((tipo.valor ?? 'CNPJ') == 'CNPJ')
              BotaoBusca(
                'Buscar CNPJ',
                'cnpj_find.svg',
                buscar,
                largura: TamanhosPrestadores.botaoBuscarCNPJ.largura,
                altura: TamanhosPrestadores.botaoBuscarCNPJ.altura,
                idLayout: 'TamanhosPrestadores.botaoBuscarCNPJ',
              ),
          ],
          quebra: true,
          idLayout: 'Grupo.prestador_novo.lin.1',
        ),
        lin(
          [
            CampoTexto(
              controle: nome,
              rotulo: 'Razão social / Nome',
              aoMudar: (_) => documentoDoNomeAutomatico = null,
              largura: TamanhosPrestadores.campoRazaoSocialNome.largura,
              altura: TamanhosPrestadores.campoRazaoSocialNome.altura,
              idLayout: 'TamanhosPrestadores.campoRazaoSocialNome',
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.prestador_novo.lin.2',
        ),
        if (completadoVale() && resumoReceita.isNotEmpty)
          Tx(
            resumoReceita,
            tam: Letra.apoio,
            cor: Colors.grey.shade700,
            largura: TamanhosPrestadores.rotuloResumoReceita.largura,
            altura: TamanhosPrestadores.rotuloResumoReceita.altura,
            idLayout: TamanhosPrestadores.rotuloResumoReceita.id,
          ),
        divisor(),
        Tx(
          'Certificado digital',
          peso: FontWeight.bold,
          largura: TamanhosPrestadores.rotuloCertificadoDigital.largura,
          altura: TamanhosPrestadores.rotuloCertificadoDigital.altura,
          idLayout: 'TamanhosPrestadores.rotuloCertificadoDigital',
        ),
        Marcar(
          valor: procurador,
          rotulo: 'Adicionar certificado digital como procurador do prestador',
          dica:
              'Marque quando o certificado for de outra pessoa ou empresa com '
              'procuração eletrônica do prestador (ou do responsável legal). Ele fica '
              'em Configurações › Certificado, no cartão do procurador.',
          aoMudar: (v) {
            procurador = v == true;
            d.atualizar();
          },
          rente: true,
          idLayout: 'TamanhosPrestadores.marcarCertificadoProcurador',
        ),
        Tx(
          dicaCert(),
          tam: Letra.apoio,
          cor: Colors.grey.shade600,
          largura: TamanhosPrestadores.rotuloDicaCert.largura,
          altura: TamanhosPrestadores.rotuloDicaCert.altura,
          idLayout: 'TamanhosPrestadores.rotuloDicaCert',
        ),
        lin(
          [
            Botao.contorno(
              'Selecionar certificado',
              icone: Icons.folder_open,
              aoClicar: escolherCert,
              largura: TamanhosPrestadores.botaoSelecionarPfx.largura,
              altura: TamanhosPrestadores.botaoSelecionarPfx.altura,
              idLayout: 'TamanhosPrestadores.botaoSelecionarPfx',
            ),
            Tx(
              caminhoCert.isEmpty
                  ? 'Nenhum certificado selecionado.'
                  : caminhoCert,
              tam: Letra.apoio,
              cor: Colors.grey.shade700,
              largura: TamanhosPrestadores
                  .rotuloCaminhoCertIsEmptyNenhumCertificadoSelecionadoCaminhoCert
                  .largura,
              altura: TamanhosPrestadores
                  .rotuloCaminhoCertIsEmptyNenhumCertificadoSelecionadoCaminhoCert
                  .altura,
              idLayout: TamanhosPrestadores
                  .rotuloCaminhoCertIsEmptyNenhumCertificadoSelecionadoCaminhoCert
                  .id,
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.prestador_novo.lin.3',
        ),
        lin(
          [
            CampoTexto(
              controle: senhaCert,
              rotulo: 'Senha do certificado',
              dicaMouse: 'Se o arquivo não tiver senha, deixe em branco.',
              largura: TamanhosPrestadores.campoSenhaDoCertificadoPfx.largura,
              senha: true,
              revelarSenha: true,
              altura: TamanhosPrestadores.campoSenhaDoCertificadoPfx.altura,
              idLayout: 'TamanhosPrestadores.campoSenhaDoCertificadoPfx',
            ),
            Botao.contorno(
              'Ler certificado',
              icone: Icons.badge,
              desabilitado: caminhoCert.isEmpty,
              dica: caminhoCert.isEmpty
                  ? 'Selecione o arquivo do certificado.'
                  : 'Preenche o documento e o nome pelo certificado e busca os dados do CNPJ.',
              aoClicar: lerCertificado,
              largura: TamanhosPrestadores.botaoLerCertificado.largura,
              altura: TamanhosPrestadores.botaoLerCertificado.altura,
              idLayout: 'TamanhosPrestadores.botaoLerCertificado',
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.prestador_novo.lin.4',
        ),
        Tx(
          'Depois de criar: preencha os tributos do prestador e confira os '
          'dados em Configurações › Prestador.',
          tam: Letra.apoio,
          cor: Colors.grey.shade600,
          largura: TamanhosPrestadores
              .rotuloDepoisDeCriarPreenchaOsTributosDoPrestador
              .largura,
          altura: TamanhosPrestadores
              .rotuloDepoisDeCriarPreenchaOsTributosDoPrestador
              .altura,
          idLayout:
              'TamanhosPrestadores.rotuloDepoisDeCriarPreenchaOsTributosDoPrestador',
        ),
      ],
      justa: true,
      espaco: 12,
      idLayout: 'Grupo.prestador_novo.col.1',
    ),
    acoes: (_) => [
      Botao.texto(
        'Cancelar',
        aoClicar: app.fecharDialogo,
        largura: TamanhosPrestadores.botaoCancelar.largura,
        altura: TamanhosPrestadores.botaoCancelar.altura,
        idLayout: 'TamanhosPrestadores.botaoCancelar',
      ),
      Botao(
        'Criar prestador',
        icone: Icons.save,
        aoClicar: salvar,
        largura: TamanhosPrestadores.botaoCriarPrestador.largura,
        altura: TamanhosPrestadores.botaoCriarPrestador.altura,
        idLayout: 'TamanhosPrestadores.botaoCriarPrestador',
      ),
    ],
    idLayout: 'Janela.prestador_novo.Dialogo.1',
  );
  tipo = d.suspensa(valor: 'CNPJ', opcoes: tiposDocumento);
  doc = d.texto();
  nome = d.texto();
  senhaCert = d.texto();
  app.mostrarDialogo(d);
}
