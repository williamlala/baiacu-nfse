/// Janela "Adicionar prestador" e as peças de documento/busca que outros cadastros usam.
library;

import 'package:flutter/material.dart';

import '../kit/arquivos.dart';
import '../kit/campo.dart';
import '../kit/flet.dart';
import '../kit/svg_suave.dart';
import '../editor_layout.dart';
import 'app.dart';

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
  // Cadastro completado pela consulta do CNPJ (vai junto na criação) e para qual documento.
  Map<String, Object?>? completado;
  var completadoDoc = '';
  var resumoReceita = '';
  var buscando = false;

  bool completadoVale() =>
      completado != null && completadoDoc == soDoc(doc.text);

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
          ...(completadoVale()
              ? completado!
              // regime vazio: o da Receita entra sem "troca"
              : {'tipo_doc': 'CNPJ', 'documento': numero, 'opSimpNac': ''}),
          'xNome': nomeAntes.toUpperCase(),
        }, origem: 'prestadores');
      } catch (e) {
        app.toast('Falha ao consultar CNPJ: $e', erro: true);
        return;
      } finally {
        buscando = false;
      }
      // a janela fechou ou o documento mudou enquanto a consulta andava
      if (!d.aberto || soDoc(doc.text) != numero) return;
      final f = Map<String, Object?>.from(r['form'] as Map);
      completado = f;
      completadoDoc = numero;
      resumoReceita = (r['resumo'] as String?) ?? '';
      final x = (f['xNome'] as String?) ?? '';
      // só se o nome continua como estava (vazio) quando a consulta saiu
      if (nomeAntes.isEmpty && nome.text.trim().isEmpty && x.isNotEmpty) {
        nome.text = x;
      }
      app.toast((r['mensagem'] as String?) ?? 'Dados preenchidos pelo CNPJ.');
      d.atualizar();
    });
  }

  /// Lê o .pfx com a senha: o documento e o nome do titular preenchem os campos vazios, e um
  /// e-CNPJ já busca o resto na Receita.
  Future<void> lerCertificado() async {
    if (caminhoCert.isEmpty) {
      app.toast('Selecione o certificado (.pfx) do prestador.', erro: true);
      return;
    }
    if (senhaCert.text.trim().isEmpty) {
      app.toast('Informe a senha do certificado.', erro: true);
      return;
    }
    List lido;
    try {
      lido = await chamar<List>('cadastro.inspect_certificate', {
        'caminho': caminhoCert,
        'senha': senhaCert.text.trim(),
      });
    } catch (e) {
      app.toast('$e', erro: true);
      return;
    }
    if (!app.viva || !d.aberto) return;
    final docCert = soDoc('${lido[0]}');
    final titular = nomeDoSujeito('${lido[1]}');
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
    final mesmaRaiz = atual.length == 14 &&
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
    if (nome.text.trim().isEmpty && titular.isNotEmpty) {
      nome.text = titular.toUpperCase();
    }
    d.atualizar();
    app.toast('Documento e nome lidos do certificado.');
    if ((tipo.valor ?? 'CNPJ') == 'CNPJ') buscar(automatico: true);
  }

  Future<void> escolherCert() async {
    if (!await app.autorizarAcao('prestadores.adicionar')) return;
    String? caminho;
    try {
      caminho = await escolherArquivo(
        titulo: 'Selecionar certificado (.pfx) do prestador',
        extensoes: const ['pfx'],
      );
    } catch (e) {
      app.toast('Não foi possível abrir o diálogo: $e', erro: true);
      return;
    }
    if (caminho != null) {
      caminhoCert = caminho;
      d.atualizar();
    }
  }

  Future<void> salvar() async {
    if (!await app.autorizarAcao('prestadores.adicionar')) return;
    if (caminhoCert.isEmpty) {
      app.toast('Selecione o certificado (.pfx) do prestador.', erro: true);
      return;
    }
    if (senhaCert.text.trim().isEmpty) {
      app.toast('Informe a senha do certificado.', erro: true);
      return;
    }
    final tipoDoc = tipo.valor ?? 'CNPJ';
    String criado;
    try {
      criado = await chamar<String>(
        'cadastro.create_prestador_com_certificado',
        {
          'documento': doc.text,
          'xNome': nome.text.toUpperCase(),
          'tipo_doc': tipoDoc,
          'caminho': caminhoCert,
          'senha': senhaCert.text.trim(),
          'procurador': procurador,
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
    app.recarregarPrestadores();
    final podeOperar = app.ddPrestador.opcoes.any((o) => o.chave == criado);
    app.fecharEsta(d);
    if (podeOperar) app.trocarPrestador(criado);
    app.toast(
      podeOperar
          ? (completadoVale()
                ? 'Prestador criado com certificado e com os dados da Receita. Confira em Configurações.'
                : 'Prestador criado com certificado. Confira os dados em Configurações.')
          : 'Prestador criado com certificado. É preciso liberar o vínculo para operá-lo.',
    );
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
              aoMudar: (_) {
                if (completado != null && !completadoVale()) {
                  completado = null;
                  resumoReceita = '';
                  d.atualizar();
                }
              },
              altura: TamanhosPrestadores.campoDocumento.altura,
              idLayout: 'TamanhosPrestadores.campoDocumento',
            ),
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
            idLayout: 'TamanhosPrestadores.rotuloResumoReceita',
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
              'Selecionar .pfx',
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
              idLayout: 'TamanhosPrestadores.rotuloCaminhoCertIsEmptyNenhumCertificadoSelecionadoCaminhoCert',
            ),
          ],
          quebra: true,
          idLayout: 'Grupo.prestador_novo.lin.3',
        ),
        lin(
          [
            CampoTexto(
              controle: senhaCert,
              rotulo: 'Senha do certificado (.pfx)',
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
                  ? 'Selecione o .pfx e digite a senha.'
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
          idLayout: 'TamanhosPrestadores.rotuloDepoisDeCriarPreenchaOsTributosDoPrestador',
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
