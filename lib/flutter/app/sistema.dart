/// Pontes com o sistema: abrir um arquivo/endereço no programa padrão, abrir um PDF no leitor
/// que vem com o programa, copiar para a área de transferência. O que fala com o Windows fica em
/// sistema_nativo.dart; no navegador, em sistema_web.dart.
library;

import 'package:flutter/services.dart';

import 'app.dart';
import 'sistema_nativo.dart' if (dart.library.js_interop) 'sistema_web.dart';

export 'sistema_nativo.dart' if (dart.library.js_interop) 'sistema_web.dart'
    show abrirNoSistema, abrirEndereco, abrirPdfNativo;

// ---- o que as telas chamam ------------------------------------------------------- //
/// PDF: o leitor que vem com o programa, ou o padrão do Windows se o usuário desmarcou
/// "Usar leitor PDF nativo" (Configurações > Outros). O resto vai para o programa padrão.
void abrirCaminho(App app, String caminho) {
  try {
    if (caminho.toLowerCase().endsWith('.pdf') && app.pdfNativo) {
      abrirPdfNativo(caminho).catchError((Object e) {
        app.toast('$e', erro: true);
      });
    } else {
      abrirNoSistema(caminho);
    }
  } catch (e) {
    app.toast('$e', erro: true);
  }
}

/// Abre um endereço no navegador padrão do sistema.
void abrirUrl(App app, String url) {
  if (url.isEmpty) return;
  try {
    abrirNoNavegador(url);
  } catch (e) {
    registrar('Falha ao abrir a URL $url: $e', nivel: 'error');
    app.toast('Não consegui abrir o navegador: $e', erro: true);
  }
}

/// Abre as configurações de data e hora do Windows (só no programa: ver Relogio.podeAcertar).
void abrirAjusteDaHora(App app) {
  try {
    abrirNoNavegador('ms-settings:dateandtime');
    registrar('Configurações de data e hora do Windows abertas.');
  } catch (e) {
    app.toast('Não consegui abrir as configurações de data e hora do Windows: $e', erro: true);
  }
}

/// Copia para a área de transferência.
void copiar(
  App app,
  String texto, {
  String aviso = 'Copiado para a área de transferência.',
  void Function()? aoCopiar,
}) {
  if (texto.isEmpty) return;
  Clipboard.setData(ClipboardData(text: texto)).then(
    (_) {
      aoCopiar?.call();
      app.toast(aviso);
    },
    onError: (Object e) {
      registrar(
        'Falha ao copiar para a área de transferência: $e',
        nivel: 'error',
      );
      app.toast(
        'Não consegui copiar — selecione o texto e use Ctrl+C.',
        erro: true,
      );
    },
  );
}
