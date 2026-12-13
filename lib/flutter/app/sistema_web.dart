/// Pontes com o sistema no navegador: endereços abrem numa aba nova; arquivos do computador e o
/// leitor de PDF que vem com o programa não existem aqui.
library;

import 'package:web/web.dart' as web;

import '../canal_nucleo.dart';

/// Abre o endereço numa aba nova, sem dar a ela acesso a esta página.
void abrirNoNavegador(String url) {
  web.window.open(url, '_blank', 'noopener,noreferrer');
}

/// No navegador só existem os arquivos que vieram do servidor (endereço `blob:`, como o DANFSe
/// para ver) e os publicados (https): abrem numa aba nova. Arquivos do computador, não.
void abrirNoSistema(String caminho) {
  // Um endereço https (o manual publicado, por exemplo) também abre numa aba nova.
  if (caminho.startsWith('https://')) return abrirEndereco(caminho);
  if (!caminho.startsWith('blob:')) {
    throw indisponivelNoNavegador('Abrir um arquivo deste computador');
  }
  web.window.open(caminho, '_blank');
}

/// Abre um endereço https numa aba nova (só https: nada de arquivo ou outro esquema).
void abrirEndereco(String url) {
  final u = Uri.tryParse(url);
  if (u == null || u.scheme != 'https' || u.host.isEmpty) {
    throw ArgumentError('Endereço inválido: $url');
  }
  abrirNoNavegador(u.toString());
}

/// O leitor de PDF que vem com o programa só existe no computador: no navegador, o PDF vindo do
/// servidor abre no leitor do próprio navegador.
Future<void> abrirPdfNativo(String caminho) async => abrirNoSistema(caminho);
