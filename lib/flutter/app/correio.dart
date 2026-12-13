/// Envio da NFS-e por e-mail ao tomador (o trabalho é do núcleo; aqui ficam o aviso de
/// progresso, o registro e a leitura em cache da configuração).
library;

import 'dart:async';

import 'app.dart';

int _geracaoEmail = 0;
String? _lendoEmailDe;

/// Esquece a config de e-mail em cache (o cartão E-mail foi salvo): a próxima tela relê.
void esquecerConfigEmail(App app) {
  _geracaoEmail++;
  _lendoEmailDe = null;
  app.emailCfg = null;
}

/// Config de e-mail do prestador em uso, em cache. Invalidada ao salvar o cartão E-mail e
/// na troca de prestador. Chamada pelo desenho da Consulta: no Modo Cliente a leitura vai ao
/// servidor em segundo plano e, até chegar, o e-mail conta como desabilitado; a tela
/// redesenha quando ela chega.
Map<String, dynamic> configEmail(App app) {
  final p = app.prestador;
  if (app.emailCfg != null && app.emailCfgPrest == p) return app.emailCfg!;
  if (p.isEmpty) return _guardarEmail(app, p, <String, dynamic>{});
  if (_lendoEmailDe == p) return const <String, dynamic>{};
  final geracao = _geracaoEmail;
  FutureOr<Map<String, dynamic>> lido;
  try {
    lido = agoraMapa('correio.get_settings', {'prestador': p});
  } catch (e) {
    return _falhaEmail(app, p, e);
  }
  if (lido is! Future<Map<String, dynamic>>) return _guardarEmail(app, p, lido);
  _lendoEmailDe = p;
  lido.then(
    (cfg) {
      if (_lendoEmailDe == p) _lendoEmailDe = null;
      if (geracao != _geracaoEmail || !app.viva || app.prestador != p) return;
      _guardarEmail(app, p, cfg);
      app.atualizar();
    },
    onError: (Object e) {
      if (_lendoEmailDe == p) _lendoEmailDe = null;
      if (geracao != _geracaoEmail || !app.viva || app.prestador != p) return;
      _falhaEmail(app, p, e); // a tela já mostra o e-mail como desabilitado
    },
  );
  return const <String, dynamic>{};
}

Map<String, dynamic> _guardarEmail(App app, String p, Map<String, dynamic> cfg) {
  app.emailCfg = cfg;
  app.emailCfgPrest = p;
  return cfg;
}

Map<String, dynamic> _falhaEmail(App app, String p, Object e) {
  // Sem conexão com o servidor (Modo Cliente): trata como desabilitado só agora, sem guardar,
  // para ler de novo quando a conexão voltar.
  if (e is ErroNucleo &&
      (e.tipo == 'ServidorReconectando' || e.tipo == 'ServidorDesconectado')) {
    return <String, dynamic>{};
  }
  // config ilegível: trata como desabilitado
  return _guardarEmail(app, p, <String, dynamic>{});
}

// A resposta por ambiente da configuração em uso (a Consulta pergunta a cada LINHA).
Map<String, dynamic>? _ativoDe;
final Map<String, bool> _ativoPara = {};

bool emailAtivoPara(Map<String, dynamic> cfg, String ambiente) {
  if (cfg.isEmpty) return false;
  if (!identical(cfg, _ativoDe)) {
    _ativoDe = cfg;
    _ativoPara.clear();
  }
  final ja_ = _ativoPara[ambiente];
  if (ja_ != null) return ja_;
  bool ativo;
  try {
    ativo = ja<bool>('correio.ativo_para', {
      'settings': cfg,
      'ambiente': ambiente,
    });
  } catch (_) {
    return false;
  }
  return _ativoPara[ambiente] = ativo;
}

bool emailAutoPara(Map<String, dynamic> cfg, String ambiente) {
  if (cfg.isEmpty) return false;
  return ja<bool>('correio.auto_para', {'settings': cfg, 'ambiente': ambiente});
}

/// Envia a nota de [chave] ao e-mail cadastrado do tomador. [prest] explícito: quando vem da
/// emissão é o prestador de quem emitiu (o usuário pode ter trocado de prestador no meio).
void enviarNfseEmail(
  App app, {
  required String tomador,
  required String chave,
  String ambiente = '',
  String rotulo = '',
  String prest = '',
  bool aposEmissao = false,
}) {
  final permissao = aposEmissao ? 'emitir.email' : 'consultar.email';
  if (!app.temPermissao(permissao, somenteLogado: aposEmissao)) {
    if (!aposEmissao) {
      app.exigirPermissao(
        permissao,
        () => enviarNfseEmail(
          app,
          tomador: tomador,
          chave: chave,
          ambiente: ambiente,
          rotulo: rotulo,
          prest: prest,
        ),
      );
    }
    return;
  }
  final prestador = prest.isEmpty ? app.prestador : prest;
  if (tomador.isEmpty || chave.isEmpty) {
    app.toast('NFS-e sem tomador ou chave para enviar por e-mail.', erro: true);
    return;
  }
  final nome = rotulo.isEmpty
      ? 'NFS-e de chave …${chave.length > 8 ? chave.substring(chave.length - 8) : chave}'
      : rotulo;
  // Aviso de progresso: fica na tela até o envio terminar; envios simultâneos empilham.
  final h = app.toastProgresso('Enviando $nome por e-mail ao tomador…');
  app.emSegundoPlano(() async {
    try {
      final r = Map<String, dynamic>.from(
        await chamar<Map>('correio.enviar_nfse', {
          if (aposEmissao) 'origem': 'emitir',
          'prestador': prestador,
          'tomador': tomador,
          'chave': chave,
          'ambiente': ambiente,
        }),
      );
      // O e-mail pode ter saído SEM a DANFSe (falha ao gerar o PDF): dizer só "enviado"
      // esconderia isso.
      final semPdf = (r['danfse_anexado'] ?? true) == true
          ? ''
          : ' (sem o DANFSe: ${r['danfse_error'] ?? 'PDF indisponível'})';
      app.toastFim(
        h,
        'E-mail enviado para ${r['to']} — $nome.$semPdf',
        erro: semPdf.isNotEmpty,
      );
      registrar(
        'NFS-e enviada por e-mail (prestador=$prestador tomador=$tomador chave=$chave)$semPdf',
      );
    } catch (e) {
      // Cota diária estourada e senha de app revogada NÃO são "tente de novo".
      var categoria = 'outro';
      var explicacao = '$e';
      try {
        final c = ja<List>('correio.classificar_erro', {
          'tipo': e is ErroNucleo ? e.tipo : 'Exception',
          'msg': '$e',
          'dados': e is ErroNucleo ? e.dados : null,
        });
        categoria = c[0] as String;
        explicacao = c[1] as String;
      } catch (_) {}
      registrar(
        'Falha ao enviar NFS-e por e-mail [$categoria] (prestador=$prestador '
        'tomador=$tomador chave=$chave): $e',
        nivel: 'warning',
      );
      app.toastFim(
        h,
        'Falha ao enviar e-mail da $nome: $explicacao',
        erro: true,
      );
    }
  });
}
