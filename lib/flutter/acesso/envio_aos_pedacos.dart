/// Envio de arquivos grandes ao servidor pela própria conexão, aos pedaços (Baiacu pelo
/// navegador e Modo Cliente). Uma mensagem tem teto no servidor; o arquivo não: o que passa de
/// [maximoNoPedido] sobe em pedaços de [pedacoDoEnvio] para uma ficha, e o pedido leva só a
/// ficha (`arquivo_ficha` ou, num pedido grande como um lote importado, `parametros_ficha`). O
/// servidor confere o espaço em disco.
library;

import 'dart:convert';
import 'dart:typed_data';

import '../canal_nucleo.dart' show ErroNucleo;

/// Até aqui o arquivo (ou o pedido) vai inteiro numa mensagem, como sempre foi.
const maximoNoPedido = 1024 * 1024;

/// Tamanho de cada pedaço (em base64, cabe com folga na mensagem do navegador, de 2 MB).
const pedacoDoEnvio = 512 * 1024;

/// Chama um método no servidor e devolve o valor (o `rpc` de cada conexão).
typedef ChamadaServidor = Future<Object?> Function(String metodo, Map<String, Object?> argumentos);

/// Sobe [dados] aos pedaços e devolve a ficha. [aoAvisar] recebe o andamento
/// (`{'etapa': 'Enviando o arquivo ao servidor: 40%'}`). Depois de uma queda, continua do que
/// o servidor diz que já chegou.
Future<String> enviarAosPedacos(
  ChamadaServidor chamar,
  Uint8List dados, {
  void Function(Object?)? aoAvisar,
  String oQue = 'o arquivo',
}) async {
  final Map preparo;
  try {
    preparo = await chamar('transferencia.preparar_envio', {'total': dados.length}) as Map;
  } on ErroNucleo catch (e) {
    // Servidor anterior a esta versão: recebia até ~1 MB numa mensagem só.
    if (e.tipo == 'OperacaoIndisponivel') {
      throw ErroNucleo(
        'ValueError',
        'Este servidor só recebe arquivos de até 1 MB. Atualize o Baiacu NFS-e Server para '
            'enviar arquivos maiores.',
      );
    }
    rethrow;
  }
  final ficha = preparo['ficha'] as String;
  var inicio = 0;
  var dezena = -1;
  var repeticoes = 0;
  while (inicio < dados.length) {
    final fim = inicio + pedacoDoEnvio < dados.length ? inicio + pedacoDoEnvio : dados.length;
    final Map r;
    try {
      r = await chamar('transferencia.enviar', {
        'ficha': ficha,
        'inicio': inicio,
        'dados': base64Encode(Uint8List.sublistView(dados, inicio, fim)),
      }) as Map;
    } on ErroNucleo catch (e) {
      final recebido = e.dados is Map ? (e.dados as Map)['recebido'] : null;
      if (e.tipo == 'EnvioFora' && recebido is num && ++repeticoes <= 5) {
        inicio = recebido.toInt();
        continue;
      }
      rethrow;
    }
    repeticoes = 0;
    inicio = (r['recebido'] as num).toInt();
    final pct = dados.isEmpty ? 100 : inicio * 100 ~/ dados.length;
    if (pct ~/ 10 != dezena) {
      dezena = pct ~/ 10;
      aoAvisar?.call({'etapa': 'Enviando $oQue ao servidor: $pct%'});
    }
  }
  return ficha;
}

/// Os parâmetros de um pedido que não cabem numa mensagem sobem antes; o pedido leva a ficha.
/// Devolve o pedido como vai ao servidor.
Future<Map<String, Object?>> pedidoQueCabe(
  ChamadaServidor chamar,
  Map<String, Object?> pedido, {
  void Function(Object?)? aoAvisar,
}) async {
  final metodo = '${pedido['metodo'] ?? ''}';
  final parametros = pedido['parametros'];
  if (metodo.startsWith('transferencia.') || parametros is! Map) return pedido;
  final texto = utf8.encode(jsonEncode(parametros));
  if (texto.length <= maximoNoPedido) return pedido;
  final ficha = await enviarAosPedacos(chamar, texto, aoAvisar: aoAvisar, oQue: 'os dados');
  return {...pedido}
    ..remove('parametros')
    ..['parametros_ficha'] = ficha;
}
