/// Seletores de arquivos no navegador. "Abrir" lê o arquivo na própria página (ele sobe ao
/// servidor junto da operação, ou a tela o lê ali mesmo); "Salvar como" baixa com o nome
/// sugerido e o navegador decide a pasta (Downloads, ou pergunta).
library;

import 'dart:async';
import 'dart:js_interop';
import 'dart:typed_data';

import 'package:web/web.dart' as web;

import '../acesso/nucleo_servidor_web.dart'
    show
        FichaServidor,
        baixarDados,
        baixarDaFicha,
        cancelarFicha,
        descartarGuardados,
        juntarNoServidor,
        prefixoGuardar,
        tirarGuardado;
import '../canal_nucleo.dart';
import 'zip_juntar.dart';

export '../acesso/nucleo_servidor_web.dart' show descartarGuardados;

/// Os arquivos escolhidos nesta página, pelo nome (o "caminho" que a tela guarda e mostra).
/// Escolher outro com o mesmo nome troca o conteúdo: vale o último escolhido.
final _escolhidos = <String, Uint8List>{};

/// A partir deste tamanho o arquivo é "grande": quem escolheu é avisado de que o envio pode
/// demorar (não há teto; o servidor recebe aos pedaços).
const arquivoGrande = 10 * 1024 * 1024;

/// Quem avisa do arquivo grande (a casca põe aqui o aviso na tela).
void Function(String nome, int tamanho)? aoEscolherArquivoGrande;

/// O conteúdo de um arquivo escolhido nesta página (nulo se o nome não veio do "Abrir").
Uint8List? arquivoEscolhido(String nome) => _escolhidos[nome];

/// "Abrir" no navegador: devolve o nome do arquivo escolhido, ou nulo se o usuário desistiu.
Future<String?> escolherArquivo({
  required String titulo,
  List<String> extensoes = const [],
}) async {
  final entrada = web.HTMLInputElement()
    ..type = 'file'
    ..accept = extensoes.map((e) => '.$e').join(',');
  final escolha = Completer<web.File?>();
  entrada.addEventListener(
    'change',
    ((web.Event _) {
      final lista = entrada.files;
      if (!escolha.isCompleted) {
        escolha.complete(lista == null || lista.length == 0 ? null : lista.item(0));
      }
    }).toJS,
  );
  entrada.addEventListener(
    'cancel',
    ((web.Event _) {
      if (!escolha.isCompleted) escolha.complete(null);
    }).toJS,
  );
  entrada.click();
  final arquivo = await escolha.future;
  if (arquivo == null) return null;
  if (arquivo.size > arquivoGrande) aoEscolherArquivoGrande?.call(arquivo.name, arquivo.size);
  final dados = (await arquivo.arrayBuffer().toDart).toDart.asUint8List();
  _escolhidos[arquivo.name] = dados;
  return arquivo.name;
}

/// O navegador não deixa escolher pastas do computador.
Future<String?> escolherPasta({String? pastaInicial}) =>
    Future.error(indisponivelNoNavegador('Escolher uma pasta deste computador'));

/// "Salvar como" no navegador: o próprio navegador decide a pasta (Downloads, ou pergunta).
/// Devolve só o nome sugerido; quem grava baixa o arquivo com esse nome.
Future<String?> salvarArquivo({
  required String titulo,
  String nome = '',
  List<String> extensoes = const [],
}) async {
  if (nome.isNotEmpty) return nome;
  return extensoes.isEmpty ? 'arquivo' : 'arquivo.${extensoes.first}';
}

/// Lê o arquivo escolhido no "Abrir" desta página (até [limite] bytes).
Future<Uint8List> lerArquivoEscolhido(
  String caminho, {
  required int limite,
  required String excede,
}) async {
  final dados = _escolhidos[caminho];
  if (dados == null) throw const FormatException('Selecione o arquivo de novo.');
  if (dados.length > limite) throw FormatException(excede);
  return dados;
}

/// Copia o arquivo que o núcleo gerou (como a DANFSe) para o destino do "Salvar como". No
/// navegador, o que o servidor gerou já está num endereço `blob:` desta página: baixa com o nome
/// escolhido.
Future<void> copiarParaEscolhido(String origem, String destino) async {
  (web.HTMLAnchorElement()
        ..href = origem
        ..download = destino.split(RegExp(r'[\\/]')).last)
      .click();
  Timer(const Duration(minutes: 1), () => web.URL.revokeObjectURL(origem));
}

/// "Salvar como" no navegador: baixa os dados com o nome escolhido.
Future<void> gravarArquivoEscolhido(String destino, List<int> dados) async =>
    baixarDados(Uint8List.fromList(dados), destino.split(RegExp(r'[\\/]')).last);

/// Destino de um arquivo que o servidor gera e que a página guarda, em vez de baixar, para
/// entrar no .zip de [baixarPacote]. [nome] é o caminho dele dentro do .zip.
String destinoGuardado(String nome) => '$prefixoGuardar$nome';

/// Baixa num único .zip ([nome]) o que foi guardado com [destinoGuardado]: o .zip guardado
/// como [base] (se houver) recebe os [anexos], cada um com o seu caminho. Com os arquivos no
/// servidor (ficha), o servidor junta e o navegador baixa o .zip pronto, de qualquer tamanho.
/// Com os arquivos na página (servidor que manda o arquivo inteiro), a página junta; se esse
/// .zip não aceitar anexos (formato ZIP64), cada arquivo baixa à parte e a resposta é false.
Future<bool> baixarPacote(
  String nome, {
  String? base,
  List<String> anexos = const [],
}) async {
  final arquivo = nome.split(RegExp(r'[\\/]')).last;
  final zip = base == null ? null : tirarGuardado(base);
  final novos = <String, Object>{
    for (final a in anexos)
      if (tirarGuardado(a) case final guardado?) a: guardado,
  };
  descartarGuardados();
  if ((zip == null || zip is FichaServidor) &&
      novos.values.every((g) => g is FichaServidor)) {
    if (zip is FichaServidor && novos.isEmpty) {
      baixarDaFicha(zip.ficha, arquivo);
      return true;
    }
    try {
      final pacote = await juntarNoServidor(
        arquivo,
        base: zip as FichaServidor?,
        anexos: novos.cast<String, FichaServidor>(),
      );
      baixarDaFicha(pacote.ficha, arquivo);
      return true;
    } catch (_) {
      if (zip is FichaServidor) cancelarFicha(zip.ficha);
      for (final g in novos.values) {
        if (g is FichaServidor) cancelarFicha(g.ficha);
      }
      rethrow;
    }
  }
  final noZip = zip is Uint8List ? zip : null;
  final naPagina = <String, Uint8List>{
    for (final MapEntry(:key, :value) in novos.entries)
      if (value is Uint8List) key: value,
  };
  final junto = juntarAoZip(noZip, naPagina);
  if (junto != null) {
    baixarDados(junto, arquivo);
    return true;
  }
  if (noZip != null) baixarDados(noZip, arquivo);
  for (final MapEntry(:key, :value) in naPagina.entries) {
    baixarDados(value, key.split('/').last);
  }
  return false;
}
