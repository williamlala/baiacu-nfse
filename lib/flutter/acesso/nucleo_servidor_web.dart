/// Conexão do Baiacu pelo navegador com o Baiacu NFS-e Server: o mesmo canal do Modo Cliente
/// (retomada, pedidos conferidos depois de uma queda), rodando na própria página. No navegador
/// não há isolates nem espera síncrona; o WebSocket vai à ponte do servidor (canal_socket_web.dart).
library;

import 'dart:async';
import 'dart:convert';
import 'dart:js_interop';
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show ValueListenable, ValueNotifier;
import 'package:web/web.dart' as web;

import '../canal_nucleo.dart';
import '../kit/arquivos_web.dart' show arquivoEscolhido;
import 'canal_servidor.dart';
import 'envio_aos_pedacos.dart';

class NucleoServidor implements ConexaoServidor {
  NucleoServidor._(this._canal) {
    _ativo = this;
    _canal.situacao.listen((s) => _situacao.value = s);
    unawaited(
      _canal.fim.whenComplete(() {
        if (identical(_ativo, this)) _ativo = null;
        if (_situacao.value.fase != FaseConexao.encerrada) {
          _situacao.value = const SituacaoConexao(FaseConexao.encerrada);
        }
      }),
    );
  }

  /// A conexão desta página (para juntar e cancelar os arquivos guardados no servidor).
  static NucleoServidor? _ativo;

  final CanalServidor _canal;
  final _situacao = ValueNotifier(const SituacaoConexao.conectada());

  /// Fase da conexão: a tela cobre tudo com o aviso de reconexão enquanto ela cai e volta.
  ValueListenable<SituacaoConexao> get situacao => _situacao;

  /// Por que a conexão terminou (vazio: terminou sem explicação).
  String get mensagemDoFim => _situacao.value.fase == FaseConexao.encerrada
      ? _situacao.value.mensagem
      : '';

  /// Antecipa a próxima tentativa de reconexão.
  void tentarAgora() => _canal.tentarAgora();

  /// No navegador, [endereco] e [codigo] não são usados: a página só fala com o servidor que a
  /// serviu, e a ponte dele identifica este navegador.
  static Future<NucleoServidor> conectar(
    String endereco,
    String codigo,
    String identificador,
  ) async => NucleoServidor._(
    await CanalServidor.conectar(endereco, codigo, identificador),
  );

  @override
  Future<void> get fim => _canal.fim;
  @override
  Stream<Map<String, dynamic>> get eventos => _canal.eventos;

  @override
  Future<T> chamar<T>(String metodo, [Map<String, Object?> args = const {}]) =>
      _canal.chamar<T>(metodo, args);

  Future<T> rpc<T>(
    String metodo,
    Map<String, Object?> argumentos, {
    void Function(Object?)? aoAvisar,
  }) async {
    final parametros = {...argumentos}..remove('destino');
    final arquivo = _arquivoDaOperacao(metodo, parametros);
    final destino = argumentos['destino'];
    // O arquivo gerado fica no servidor e o navegador o baixa pelo endereço da ficha.
    final porFicha = destino is String && destino.isNotEmpty;
    // Arquivo grande (sem teto): sobe antes, aos pedaços, e o pedido leva a ficha.
    Future<Object?> servidor(String m, Map<String, Object?> a) => rpc<Object?>(m, a);
    final fichaDoArquivo = arquivo != null && arquivo.length > maximoNoPedido
        ? await enviarAosPedacos(servidor, arquivo, aoAvisar: aoAvisar)
        : null;
    final pedido = await pedidoQueCabe(servidor, {
      'metodo': metodo,
      'parametros': parametros,
      if (arquivo != null && fichaDoArquivo == null) 'arquivo': base64Encode(arquivo),
      'arquivo_ficha': ?fichaDoArquivo,
      if (porFicha) 'transferencia': true,
      if (porFicha) 'nome': _nomeDoArquivo(destino),
    }, aoAvisar: aoAvisar);
    final resposta = await _canal.chamarAcompanhando<Map<String, dynamic>>(
      'aplicativo',
      pedido,
      aoAvisar: aoAvisar,
    );
    return _receberArquivo(resposta, argumentos) as T;
  }

  /// No navegador não existe espera síncrona.
  T ja<T>(String metodo, Map<String, Object?> argumentos) =>
      throw indisponivelNoNavegador('Esta operação');

  @override
  void fechar() => _canal.fechar();
}

/// As operações que levam um arquivo escolhido nesta página, e o argumento que o nomeia (o
/// servidor grava o conteúdo numa pasta temporária e põe o caminho dela nesse argumento).
const _entradas = {
  'cadastro.inspect_certificate': 'caminho',
  'cadastro.create_prestador_com_certificado': 'caminho',
  'cadastro.import_certificate': 'caminho',
  'cadastro.import_certificate_procurador': 'caminho',
  'clientes.previa_importacao': 'origem',
  'clientes.importar_planilha': 'origem',
};

/// O conteúdo do arquivo que a operação leva, tirado dos parâmetros. Sem teto de tamanho: o
/// grande sobe aos pedaços (envio_aos_pedacos.dart); a tela já avisou ao escolher.
Uint8List? _arquivoDaOperacao(String metodo, Map<String, Object?> parametros) {
  final campo = _entradas[metodo];
  if (campo == null) return null;
  final nome = parametros.remove(campo);
  final dados = nome is String ? arquivoEscolhido(nome) : null;
  if (dados == null) throw ErroNucleo('ValueError', 'Selecione o arquivo.');
  return dados;
}

/// Destino de um arquivo que a página guarda em vez de baixar, para juntar num .zip só
/// (`guardar:Relatorios/x.csv`). O nome depois do prefixo é a chave em [tirarGuardado].
const prefixoGuardar = 'guardar:';

/// Um arquivo que ficou no servidor (ficha): o navegador o baixa por `baixar/<ficha>`.
class FichaServidor {
  const FichaServidor(this.ficha, this.nome, this.tamanho);
  FichaServidor.deJson(Map json)
    : this(json['ficha'] as String, json['nome'] as String, (json['tamanho'] as num).toInt());
  final String ficha;
  final String nome;
  final int tamanho;
}

/// O que a página guardou, por nome: o conteúdo ([Uint8List], de um servidor que manda o
/// arquivo inteiro) ou a ficha do arquivo que ficou no servidor ([FichaServidor]).
final _guardados = <String, Object>{};

/// O arquivo guardado com esse nome (e o tira da página).
Object? tirarGuardado(String nome) => _guardados.remove(nome);

/// Descarta tudo o que a página guardou (exportação cancelada, com erro ou já baixada); os
/// arquivos que ficaram no servidor saem dele.
void descartarGuardados() {
  for (final guardado in _guardados.values) {
    if (guardado is FichaServidor) cancelarFicha(guardado.ficha);
  }
  _guardados.clear();
}

/// Avisa o servidor que o arquivo da ficha não será baixado (ele o apaga).
void cancelarFicha(String ficha) {
  final canal = NucleoServidor._ativo;
  if (canal == null) return;
  unawaited(
    canal
        .rpc<Object?>('transferencia.cancelar', {'ficha': ficha})
        .then<Object?>((v) => v, onError: (Object _) => null),
  );
}

/// Junta no servidor, num .zip só ([nome]), o .zip [base] (ou um vazio) e os [anexos] (o
/// caminho de cada um dentro do .zip e a ficha dele).
Future<FichaServidor> juntarNoServidor(
  String nome, {
  FichaServidor? base,
  Map<String, FichaServidor> anexos = const {},
}) async {
  final canal = NucleoServidor._ativo;
  if (canal == null) throw ErroNucleo('ServidorDesconectado', 'A conexão com o servidor foi encerrada.');
  final ficha = await canal.rpc<Map>('transferencia.juntar', {
    'nome': nome,
    'base': base?.ficha,
    'anexos': [
      for (final MapEntry(:key, :value) in anexos.entries) {'ficha': value.ficha, 'nome': key},
    ],
  });
  return FichaServidor.deJson(ficha);
}

/// Baixa pelo próprio navegador o arquivo que ficou no servidor: direto para o disco, com a
/// barra de progresso e o "Retomar" do navegador (o servidor atende de onde parou). O endereço
/// é relativo ao `<base href>` da página (o caminho do Baiacu).
void baixarDaFicha(String ficha, String nome) {
  (web.HTMLAnchorElement()
        ..href = 'baixar/$ficha'
        ..download = nome)
      .click();
}

String _nomeDoArquivo(String destino) => destino
    .substring(destino.startsWith(prefixoGuardar) ? prefixoGuardar.length : 0)
    .split(RegExp(r'[\\/]'))
    .last;

/// O arquivo que o servidor devolveu: com destino (o nome que o "Salvar como" do navegador
/// devolveu), baixa com esse nome; com destino [prefixoGuardar], guarda na página; sem
/// destino (DANFSe para ver), abre num endereço `blob:` que a tela mostra numa aba nova.
/// Servidor desde a 1.1.1.2: com destino, o arquivo fica nele e vem a ficha.
Object? _receberArquivo(Map<String, dynamic> resposta, Map<String, Object?> argumentos) {
  final valor = resposta['valor'];
  final destino = argumentos['destino'];
  if (resposta['transferencia'] case final Map json when destino is String) {
    final ficha = FichaServidor.deJson(json);
    if (destino.startsWith(prefixoGuardar)) {
      _guardados[destino.substring(prefixoGuardar.length)] = ficha;
    } else {
      baixarDaFicha(ficha.ficha, _nomeDoArquivo(destino));
    }
    return valor;
  }
  final codificado = resposta['arquivo'];
  if (codificado is! String) return valor;
  final dados = base64Decode(codificado);
  if (destino is String && destino.startsWith(prefixoGuardar)) {
    _guardados[destino.substring(prefixoGuardar.length)] = dados;
    return valor;
  }
  if (destino is String && destino.isNotEmpty) {
    final nome = destino.split(RegExp(r'[\\/]')).last;
    baixarDados(dados, nome);
    return valor;
  }
  return enderecoDosDados(dados, 'application/pdf');
}

/// Endereço `blob:` com os dados (vale enquanto a página estiver aberta).
String enderecoDosDados(Uint8List dados, String tipo) {
  final blob = web.Blob(
    <JSAny>[dados.toJS].toJS,
    web.BlobPropertyBag(type: tipo),
  );
  return web.URL.createObjectURL(blob);
}

/// Baixa os dados com o nome dado (o navegador decide a pasta: Downloads, ou pergunta).
void baixarDados(Uint8List dados, String nome) {
  final url = enderecoDosDados(dados, 'application/octet-stream');
  (web.HTMLAnchorElement()
        ..href = url
        ..download = nome)
      .click();
  Timer(const Duration(minutes: 1), () => web.URL.revokeObjectURL(url));
}
