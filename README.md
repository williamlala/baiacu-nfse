<p align="center">
  <img src="assets/images/documentacao/capa.svg" alt="Baiacu NFS-e: nota fiscal de serviço em poucos cliques" width="100%">
</p>

<p align="center">
  <a href="https://github.com/williamlala/baiacu-nfse/releases/latest"><img src="https://img.shields.io/badge/%E2%AC%87%20Baixar%20para%20Windows-4F46E5?style=for-the-badge" alt="Baixar para Windows"></a>
  &nbsp;
  <a href="docs/Manual-Baiacu-NFS-e.pdf"><img src="https://img.shields.io/badge/Manual%20do%20usu%C3%A1rio%20(PDF)-F97316?style=for-the-badge" alt="Manual do usuário em PDF"></a>
</p>

<p align="center">
  <img src="assets/images/documentacao/baiacu-nfse-demo-completo.gif" alt="Demonstração do Baiacu NFS-e: entrada, emissão, dashboard, cofre de notas, PDF e e-mail" width="100%">
</p>

<p align="center">
  <b>Emita, envie e guarde as notas fiscais de serviço da sua empresa sem complicação.</b><br>
  Você cadastra seus clientes uma vez e, a partir daí, cada nota sai em segundos e chega no e-mail do cliente na hora.
</p>

---

## 💡 Por que usar

Emitir NFS-e não precisa ser uma tarefa chata. Com o **Baiacu NFS-e**, você não redigita os dados do cliente nem do serviço a cada nota, e não precisa ficar guardando PDF e XML em pastas espalhadas.

O programa já sabe quem é o cliente, qual serviço você presta para ele e como ele é tributado. Ele também **confere a nota antes de enviar**, para você não descobrir o erro depois.

É **gratuito**, roda no **seu computador** e já está pronto para a **Reforma Tributária**.

---

## 🚀 Como funciona

<p align="center">
  <img src="assets/images/documentacao/como-funciona.svg" alt="1. Cadastre uma vez. 2. Emita em segundos. 3. O cliente recebe na hora." width="100%">
</p>

---

## ✨ Tudo o que ele faz

<p align="center">
  <img src="assets/images/documentacao/recursos.svg" alt="Recursos do Baiacu NFS-e" width="100%">
</p>

### 📈 Dashboard de análise

- Veja faturamento bruto, líquido das notas, tributos retidos e a participação de cada cliente no total do período.
- Filtre por emissão ou competência. Em **Comparativo**, veja o faturamento bruto do recorte selecionado e dos mesmos dias ou meses nos três anos anteriores. Por exemplo, **Este mês** compara o mesmo mês de cada ano até a data de referência.
- Passe o mouse para consultar um ponto e use a roda ou as lupas para ampliar. Os valores começam ocultos. O olho ao lado de **Visão financeira** revela ou oculta os números.
- Os indicadores usam as NFS-e ativas de produção do Cofre para o prestador selecionado. Recebimentos efetivos, despesas e lucro dependem de registros próprios.

![Dashboard com comparativo anual, tributos retidos e participação de clientes fictícios](assets/images/documentacao/dashboard-financeiro.png)

#### 🌡️ Termômetro do MEI e do Simples

- Compara a receita bruta do ano, pelas notas do Cofre, com o limite do seu regime e mostra quanto ainda falta.
- A cor avisa antes de o limite chegar: verde, amarelo a partir de 60%, laranja a partir de 80% e vermelho no limite. Passou do limite? O cartão explica o que acontece com o MEI ou com o Simples e lembra de falar com o contador.
- Mostra a projeção do ano no ritmo atual. Na engrenagem do cartão você ajusta as faixas de cor, um limite próprio e a receita de fora do Cofre.

<p align="center">
  <img src="assets/images/documentacao/termometro-limite.gif" alt="Termômetro do MEI com a receita do ano subindo e a cor passando de verde para amarelo, laranja e vermelho (dados fictícios)" width="100%">
</p>

### 🧾 Emitir notas sem dor de cabeça
- **Escolha o cliente e o serviço.** Descrição, valor e tributos já vêm do cadastro; você só ajusta o que mudou.
- **Veja a nota antes de mandar.** Uma prévia mostra tudo em cartões fáceis de ler: quem presta, quem recebe, o serviço, os valores e os impostos.
- **O programa confere por você.** Antes de transmitir, ele verifica a nota e avisa o que precisa ser corrigido.
- **Alíquota do ISSQN do município na prévia.** O programa consulta no sistema nacional a alíquota que o município cadastrou para o serviço e estima o ISSQN, para você conferir antes de emitir.
- **Códigos do IBS/CBS que combinam.** No cadastro do serviço, o indicador da operação (cIndOp), o CST e a classificação tributária (cClassTrib) aparecem filtrados pelo NBS escolhido, conforme a tabela oficial de correlação (Anexo VIII da NFS-e); a tributação integral (CST 000) aparece sempre. A prévia e o lote avisam das combinações que costumam ser recusadas, e as tabelas podem ser atualizadas com um clique.
- **Caiu a internet?** A nota fica guardada numa fila e você envia depois, sem perder nada e sem refazer.
- **Errou?** Cancele ou substitua a nota pelo próprio programa.
- **Escolha a data de competência** no calendário. A data de hoje vem preenchida. A **data de emissão** também pode ser ajustada quando a nota precisa sair com outra data.
- **Registre como o cliente paga.** O botão **Vincular pagamento** anota o que já foi recebido e agenda o resto. Veja [Pagamentos](#pagamentos).
- **Relógio conferido.** A nota leva a data e a hora do computador. O programa confere esse relógio com a hora oficial do Brasil e avisa antes de emitir se ele estiver errado.

![Tela Emitir com cliente e serviço fictícios selecionados](assets/images/documentacao/emitir-nfse.png)

### 📦 Emitir em lote

- Salve um modelo por prestador e marque serviços de vários clientes de uma vez.
- Confirme o envio e acompanhe a situação de cada nota. O histórico permite corrigir pendências, retransmitir e consultar o número das notas emitidas.
- Exporte o histórico em PDF, Excel ou CSV, com opção de incluir XMLs e DANFSe disponíveis no Cofre.
- Use o ícone **Importar/exportar lote** para transferir os modelos em JSON.

![Emissão em lote simulada, com notas emitidas, a nota em processamento e a fila de espera](assets/images/documentacao/emissao-em-lote.gif)

<details>
<summary><b>Ver o lote após a conclusão</b></summary>

![Registro fictício das notas após a conclusão do lote](assets/images/documentacao/lote-concluido.png)

</details>

### 📇 Clientes e serviços organizados
- Cadastre cada cliente **uma única vez**, junto com os serviços que você presta para ele.
- **Busque o CNPJ e o CEP** pela internet para não digitar endereço na mão. A busca confere se os dados são mesmo do CNPJ consultado e não troca o telefone e o e-mail que você já cadastrou.
- Separe os clientes em **grupos** para achar todo mundo rápido.
- **Importe e exporte clientes por planilha** (Excel, OpenDocument ou CSV). Baixe o modelo, preencha e veja uma prévia com os erros de cada linha antes de gravar. O CPF/CNPJ evita duplicados, e o município pode vir pelo código IBGE ou pela cidade e UF.
- Já aceita o **novo CNPJ com letras e números**.

![Aba Serviço e Tributação no cadastro de um cliente fictício](assets/images/documentacao/cadastro-servico.png)

### 🏢 Uma empresa ou várias
- Ideal para **contadores e escritórios**: cadastre vários prestadores, cada um com o próprio certificado digital, numeração e e-mail.
- Troque de empresa em um clique, sem misturar nada.
- **Cadastre a empresa pelo CNPJ ou pelo certificado.** A razão social, o telefone, o e-mail, o município e o regime do Simples Nacional (MEI, ME/EPP) vêm da base pública da Receita.

### 🖥️ Vários computadores com os mesmos dados
- Com o **Baiacu NFS-e Server**, um computador do escritório guarda os dados de todos, e os outros usam o Baiacu no **Modo Cliente**. Cada pessoa entra com a própria conta, com o nível e as empresas liberadas para ela.
- O servidor reserva cada número de DPS sem repetir entre os computadores, sincroniza o Cofre uma vez para todos e registra quem fez o quê, em qual computador e em qual empresa.
- O painel do servidor mostra os computadores conectados e as operações em tempo real, aprova ou bloqueia computadores e reúne o backup, os logs e as atualizações. Ele também abre no navegador, pelo **Painel Servidor** da aba **WEB**.
- **O Baiacu também abre no navegador**, pelo próprio servidor: as mesmas telas e os mesmos dados, sem instalar nada no computador. Veja [Baiacu Cliente WEB](#baiacu-cliente-web).
- O servidor roda no Windows, como serviço, ou no Linux, pelo Docker. Veja [como instalar](#servidor).

![Painel do Baiacu NFS-e Server com computadores conectados e operações em tempo real (dados fictícios)](assets/images/documentacao/servidor-tempo-real.gif)

### 🗄️ Cofre de notas
- Traz do **Ambiente Nacional da NFS-e** todas as notas em que a sua empresa aparece: as que você **emitiu** e as que outras empresas emitiram **para você**.
- Procure qualquer nota por cliente, número, valor ou período. Em **Consultar** e no **Cofre**, escolha **Emissão** ou **Competência** para filtrar e exportar por essa data.
- Gere o **PDF da nota (DANFSe)** quando quiser e baixe o **XML** a qualquer momento.
- Exporte para **Excel** ou para um **relatório em PDF**, pronto para mandar ao contador.

![Tela Consultar com filtro de período, notas fictícias e ações para XML e DANFSe](assets/images/documentacao/consultar-nfse.png)

<a id="pagamentos"></a>

### 💰 Pagamentos (contas a receber)
- **Saiba quem pagou e quem falta pagar.** A tela **Pagamentos** mostra quanto há a receber, o que venceu e o que entrou no mês, com cada conta e o próximo vencimento.
- **A conta nasce sozinha.** Cada serviço cadastrado para um cliente ganha a sua conta, e cada nota emitida com pagamento vinculado vira um registro nela, com o número, o valor e os vencimentos.
- **Recebido e agendado na mesma nota.** Parte em Pix hoje e o resto para o mês que vem? Anote os dois ao emitir e, depois, dê baixa no agendado, inteiro ou em parte.

![Tela Pagamentos com contas, vencimentos e situação de clientes fictícios](assets/images/documentacao/pagamentos.png)

- **Crédito de cliente.** O cliente pagou adiantado? O valor fica guardado como crédito, e você usa nas próximas notas, inteiro ou aos poucos.
- **Conta de controle** para o que não vem de nota, como um acordo ou uma mensalidade, com repetição de até 60 meses.
- **Nada se perde.** Se uma nota com pagamento for cancelada, o que estava vinculado vai para **PENDÊNCIAS**, e você decide: usar em outra nota, deixar como crédito ou devolver. O **Histórico** guarda quem fez o quê e quando.
- **Vários computadores, um saldo só.** Com o Baiacu NFS-e Server, quem autoriza cada pagamento é o servidor: o mesmo lançamento não recebe baixa duas vezes e o mesmo crédito não é usado em duas notas.

![Vincular pagamento a uma nota, com o valor recebido, o agendado e o crédito de um cliente fictício](assets/images/documentacao/vincular-pagamento.png)

<details>
<summary><b>Ver as contas e o crédito de um cliente</b></summary>

![Gerenciar clientes, com o que um cliente fictício tem em aberto, o que já pagou e o crédito dele](assets/images/documentacao/credito-de-cliente.png)

</details>

> Por enquanto, Pagamentos serve só para o seu controle: a informação ainda não sai na NFS-e, porque falta o layout oficial.

### ✉️ Envio por e-mail
- A nota vai para o cliente **com o PDF e o XML anexados**, saindo do **seu próprio e-mail**.
- Escreva a mensagem do seu jeito, com fontes, negrito e cores, e use campos automáticos, como o nome do cliente, o número da nota e o link de consulta.

### 🔒 Seguro e privado
- **Seus dados ficam no seu computador**, guardados num banco **cifrado**. Nada vai para servidores de terceiros; a nota segue só para o sistema nacional da NFS-e.
- Tudo é protegido por uma **senha mestra**. O certificado digital e as senhas ficam guardados cifrados, nunca soltos em pastas.
- Crie **usuários com níveis de acesso** diferentes para quem trabalha com você.
- Faça **backup** de tudo em um arquivo e restaure quando precisar. O **backup automático** grava sozinho, de tempos em tempos ou num horário certo, e guarda as cópias mais recentes.
- **Aviso de certificado vencendo.** Uma faixa no topo avisa quando um certificado vence em até 30 dias ou já venceu.
- **Certificado A1 conferido na hora.** O Baiacu abre o `.pfx` exportado pelo Windows, pelas certificadoras e pelo OpenSSL, dos de proteção antiga aos de proteção mais nova. Se o arquivo tiver mais de um certificado, você escolhe qual usar vendo os dados de cada um. Certificado vencido, com chave fraca ou que não serve para a NFS-e é recusado com o motivo na tela.

### 📊 Pronto para a Reforma Tributária
- **Pronto para a cobrança da CBS e do IBS**, adiada pelo STF de 01/01/2027 para **01/03/2027** (decisão de 21/12/2026, ainda sujeita ao plenário). O programa aplica as regras de cada nota pela data de competência, sem você mudar o cadastro.
- **IBS e CBS estimados na prévia**, com a base, a alíquota e a redução de cada um, para conferir antes de emitir. Quem calcula o valor final é a SEFIN.
- Já acompanha o layout da NFS-e com **IBS e CBS** e os prazos de cada operação e do Simples Nacional, conforme o [cronograma da Receita](https://www.gov.br/receitafederal/pt-br/acesso-a-informacao/acoes-e-programas/reforma-tributaria-do-consumo/orientacoes-da-reforma-tributaria/cronograma) de 23/12/2026.
- Já traz as novas regras para **locação de imóveis**, com vencimento mensal calculado automaticamente e, no aluguel residencial, o **redutor social** corrigido pelo IPCA.
- Já emite no **layout 1.02** da NFS-e (Nota Técnica 009), em homologação e em produção, pelo endereço novo que a SEFIN abriu em 08/12/2026. As notas emitidas antes, na versão 1.01, continuam sendo consultadas e canceladas.
- **Notícias da NFS-e** no topo da tela: as publicações oficiais do portal gov.br/nfse, como Notas Técnicas e layouts novos, para ler sem sair do programa.

### 🎨 Do seu jeito
- **Personalize as cores** do programa.
- **Leitor de PDF incluído**, para abrir as notas sem instalar mais nada.
- Um **histórico** registra tudo o que aconteceu, para você saber o que foi enviado e quando. Você define quanto espaço os logs podem ocupar e por quanto tempo ficam guardados, e pode **exportá-los para o suporte** com CPF, CNPJ e e-mail mascarados.
- **Sempre atualizado:** quando sai uma versão nova, o programa avisa e se atualiza com um clique, sem mexer nos seus dados. Você escolhe quando ele procura: ao abrir o programa, a cada hora, a cada 6 horas ou uma vez por dia.

---

## ✅ O que você precisa

| | |
|---|---|
| 💻 | Computador com **Windows 10 ou 11** |
| 🔑 | **Certificado digital A1** da empresa (arquivo `.pfx`) e a senha dele |
| 🏛️ | Município que aceite a **NFS-e pelo padrão nacional** |
| 🌐 | Internet para transmitir as notas |
| 🖥️ | Para usar em vários computadores: um computador que fique ligado com o **Baiacu NFS-e Server** (Windows 10 ou 11, Windows Server ou Linux com Docker) |

---

## 🏁 Como começar

1. **Baixe** o instalador `Baiacu-NFS-e-…-windows-x64-setup.exe` em [Releases](https://github.com/williamlala/baiacu-nfse/releases/latest) e abra. Se preferir não instalar, use a versão portátil `Baiacu-NFS-e-…-x64-portable.zip`: extraia numa pasta em que você possa gravar e abra o `Baiacu NFS-e.exe`.
2. Avance as telas do instalador. Ele pede permissão de administrador **só nessa hora** e já deixa o programa pronto para **todos os usuários** do computador.
3. Crie a sua **senha mestra** e o seu usuário.
4. Cadastre a sua **empresa** e importe o **certificado digital**.
5. Faça uma nota no **ambiente de testes**, que não tem valor fiscal, para ver como tudo funciona.
6. Tudo certo? Mude para **produção** e comece a emitir. 🎉

Ficou alguma dúvida? O [**manual do usuário**](docs/Manual-Baiacu-NFS-e.pdf) explica cada tela, passo a passo.

---

<a id="servidor"></a>

## 🖥️ Baiacu NFS-e Server e Modo Cliente

Com o **Baiacu NFS-e Server**, um computador guarda o database do escritório (cadastros, certificados, notas e numeração) e atende os outros computadores, que usam o Baiacu no **Modo Cliente**. O manual explica cada tela nos capítulos 17 e 18.

### Servidor no Windows

1. No computador que vai guardar os dados, baixe `Baiacu-NFS-e-Server-…-windows-x64-setup.exe` em [Releases](https://github.com/williamlala/baiacu-nfse/releases/latest) e instale. Esse computador precisa ficar ligado enquanto os outros trabalham.
2. O instalador cria o serviço **Baiacu NFSe - Server**, que inicia com o Windows, libera o servidor no Firewall do Windows e põe o atalho do painel no Menu Iniciar e na Área de Trabalho. O painel abre com a permissão de administrador.
3. No painel, crie o database com a conta MASTER ou escolha um database que já existe. Guarde a senha mestra mostrada no fim, fora do computador.
4. Em **Configurações do servidor → Servidor**, copie o **código de acesso**.

Os computadores conectam na porta **8443**, que pode ser trocada no painel. Para conectar de fora do escritório, use uma VPN ou encaminhe a porta no roteador.

Só um Baiacu NFS-e Server pode ficar instalado por computador. Para usar outra cópia ou outra pasta, desinstale antes o servidor instalado. O painel de outra cópia avisa e oferece abrir a desinstalação. O database e os dados em ProgramData podem ser mantidos.

### Modo Cliente

1. Em cada computador, abra o Baiacu e clique em **Modo Cliente**, na tela de entrada, ou use o atalho **Baiacu NFS-e (Modo Cliente)**.
2. Em **Configurações**, crie um perfil de conexão: cole o código de acesso e informe o endereço do servidor (IP ou nome, na rede local, na VPN ou na internet) e a porta. O perfil aceita duas rotas até o mesmo servidor e a Área de Trabalho Remota (WTS).
3. Conecte e entre com a sua conta do servidor. Se o servidor pedir aprovação para computadores novos, aprove o computador em **Gerenciar dispositivos**, no painel.

Na versão instalada, os perfis de conexão ficam protegidos na conta do Windows de cada pessoa. Na versão portátil, eles ficam na pasta do Baiacu.

### WEB

A aba **WEB** das configurações do servidor tem dois cartões, cada um com a sua caixa de ativação e o seu botão de salvar: o **Painel Servidor** (o painel do servidor no navegador) e o **Baiacu Cliente WEB** (o próprio Baiacu no navegador). Os dois usam o mesmo IP, a mesma porta HTTPS e o mesmo certificado, informados no cartão Painel Servidor, e cada um fica num caminho do endereço. Salvar pede a confirmação de um usuário de nível 4 e reinicia o serviço.

#### Painel Servidor

O painel do servidor também abre no navegador. No painel do Windows, abra **Configurações do servidor → WEB**, marque **Ativar Painel Servidor**, informe o IPv4 ou o domínio de acesso, a porta HTTPS (a padrão é **8444**) e o caminho do painel (o padrão é `/`, a raiz) e clique em **Salvar Painel Servidor**. Para usar um domínio, configure também o DNS.

A porta WEB escuta de verdade no endereço e na porta informados:

| Endereço | Onde a porta WEB escuta |
|---|---|
| vazio ou `localhost` | só no próprio computador do servidor |
| um IPv4 do computador do servidor | só nesse endereço |
| outro IPv4 (como o IP público de uma VPS, que chega por NAT) ou um domínio | em todas as redes do computador do servidor |

O cartão mostra onde a porta está escutando ou, se não conseguiu, o motivo (por exemplo, a porta em uso por outro programa). Com o Painel Servidor desativado e o Baiacu Cliente WEB ativo, o IP e a porta continuam valendo para o Baiacu Cliente WEB. Liberar a porta no firewall e no provedor de nuvem fica com quem administra o servidor.

O caminho é o que vem depois do endereço, como `/admin/`: só letras minúsculas, números e hífen, ou `/` para a raiz. O caminho do Painel Servidor e o do Baiacu Cliente WEB precisam ser diferentes. Pelo navegador, o caminho do painel não muda (a página sairia do ar): use o painel do Windows ou o terminal do servidor.

No Windows, a cadeia do certificado e a chave HTTPS ficam em `%ProgramData%\Baiacu NFS-e Server\painel-web\certificado.pem` e `chave.pem`. Sem esses arquivos, a aba WEB usa o certificado interno do servidor, que o navegador não reconhece por padrão.

No navegador, o database é escolhido pelo caminho na máquina do servidor, e os backups e os logs são baixados e enviados pelo próprio navegador. A instalação, a parada e a atualização do serviço ficam no painel do Windows. No Linux, elas são feitas pelo Docker.

![Painel Servidor do Baiacu NFS-e Server no navegador, com dados fictícios](assets/images/documentacao/servidor-painel-web.gif)

#### Baiacu Cliente WEB

O próprio Baiacu também abre no navegador, sem instalar nada no computador, com as mesmas telas e os mesmos dados do servidor. Ele usa o IP, a porta e o certificado HTTPS do cartão Painel Servidor.

1. No painel do servidor, abra **Configurações do servidor → WEB**, marque **Ativar Baiacu Cliente WEB**, confira o caminho do Baiacu (o padrão é `/baiacu/`) e o máximo de conexões (o padrão é 20 navegadores ao mesmo tempo, de 1 a 500) e clique em **Salvar Baiacu Cliente WEB**.
2. No navegador, abra `https://<IP ou domínio da aba WEB>:<porta>/baiacu/`, como `https://192.168.0.10:8444/baiacu/`.
3. Entre com o usuário e a senha do Baiacu, os mesmos do Modo Cliente.

Cada navegador é uma conexão e entra como mais um computador: aparece em **Computadores** e passa pela aprovação de acesso quando ela está ligada. O certificado digital, o database e a emissão ficam no servidor, como no Modo Cliente. Arquivos escolhidos no navegador (certificado, planilha de clientes, lote) vão para o servidor, e PDF, XML, planilhas e backups são baixados pelo navegador.

No navegador não há atualizador, leitor de PDF próprio nem Área de Trabalho Remota: a página acompanha a versão do servidor, e o PDF da nota abre numa aba nova. Use um navegador atual, como Edge, Chrome ou Firefox.

### Servidor no Linux, com Docker

Cada versão traz um pacote para cada arquitetura, com o `.sha256` ao lado. Descubra a do servidor com `uname -m` (`x86_64` é amd64; `aarch64` é arm64):

| Arquivo | Para |
|---|---|
| `Baiacu-NFS-e-Server-<versão>-linux-amd64.tar.gz` | Intel e AMD de 64 bits |
| `Baiacu-NFS-e-Server-<versão>-linux-arm64.tar.gz` | ARM de 64 bits |

O pacote traz a imagem, o `compose.yaml` e o `instalar.sh`. Copie-o para a pasta do servidor (por exemplo, `/docker/baiacu-server`), extraia e instale:

```sh
sha256sum -c Baiacu-NFS-e-Server-<versão>-linux-amd64.tar.gz.sha256
tar -xzf Baiacu-NFS-e-Server-<versão>-linux-amd64.tar.gz
sh instalar.sh
```

O `instalar.sh` confere se o pacote é da arquitetura do servidor, carrega a imagem (`baiacu-nfse-server:<versão>` e `:latest`), cria a pasta `dados` com o dono certo (usa `sudo` quando precisa), sobe o serviço e mostra como fazer a primeira configuração. A conferência do `.sha256` é opcional, mas recomendada.

O contêiner roda com o usuário `10001`. A pasta `dados` guarda a configuração, os certificados internos, o database e os logs.

O contêiner usa a rede do próprio servidor (`network_mode: host`): as portas e o endereço configurados no Baiacu são os reais, sem remapeamento no Compose. Depois da instalação, o Painel Servidor (aba WEB) escuta só em `127.0.0.1:8444`, e a porta dos computadores (8443) abre quando o database é configurado. Se uma delas estiver ocupada por outro programa, troque-a pelo terminal; o motivo aparece no resumo das configurações. No Docker Desktop (Windows e macOS), ative **Settings › Resources › Network › Enable host networking** e recrie o contêiner com `docker compose up -d --force-recreate`: sem isso, as portas do servidor não aparecem no computador. Depois de reiniciar o Docker Desktop ou o computador, rode `docker compose restart` pelo mesmo motivo.

Para a primeira configuração, use o terminal:

```sh
docker compose exec baiacu baiacu-painel
```

Ou, de outro computador, abra um túnel SSH (`ssh -N -L 8444:127.0.0.1:8444 usuário@servidor`) e use o link com o código de instalação que aparece em `docker compose logs baiacu`. Crie a conta MASTER e guarde a senha mestra exibida no fim. O servidor reinicia e passa a aceitar os computadores.

Para abrir o painel pela rede, informe no terminal, em **Portas e WEB → Painel Servidor**, o IPv4 ou o domínio de acesso, a porta HTTPS e o caminho, como na tabela da aba WEB acima. O Baiacu Cliente WEB é ativado no mesmo menu, em **Portas e WEB → Baiacu Cliente WEB** (caminho e máximo de conexões). Para o navegador confiar no HTTPS, coloque a cadeia PEM em `dados/painel-web/certificado.pem` e a chave PEM em `dados/painel-web/chave.pem`, legíveis pelo usuário do contêiner, e reinicie o serviço. O certificado vale para a aba WEB (Painel Servidor e Baiacu Cliente WEB); os computadores continuam usando o certificado indicado pelo código de acesso.

Para atualizar, faça um backup e repita os mesmos comandos com o pacote da versão nova, na mesma pasta. A pasta `dados` é mantida, e os computadores precisam conectar de novo.

O servidor procura versão nova no GitHub a cada 12 horas (e quando você pede, em **Versão e atualização** no terminal ou em **Configurações › Servidor › Atualizações** no Painel Servidor). Quando encontra, os dois painéis avisam e mostram os comandos que baixam o pacote da sua arquitetura, conferem a impressão digital do catálogo assinado e rodam o `instalar.sh`. O servidor não se atualiza sozinho.

<details>
<summary><b>Instalar sem o instalar.sh</b></summary>
<br>

```sh
tar -xzf Baiacu-NFS-e-Server-<versão>-linux-amd64.tar.gz
docker load -i baiacu-nfse-server-<versão>-amd64.tar
sudo install -d -m 0700 -o 10001 -g 10001 dados
docker compose up -d
docker compose logs baiacu
```

A imagem também traz uma cópia do `compose.yaml`: `docker run --rm --entrypoint cat baiacu-nfse-server:latest /opt/baiacu/compose.yaml > compose.yaml`.

</details>

<details>
<summary><b>Gerar a imagem a partir do código-fonte</b></summary>
<br>

Compile o Painel Servidor (`painel-web`) e o Baiacu Cliente WEB (`baiacu-web`) na raiz do código. O núcleo do navegador (`nucleo.wasm`) precisa do alvo `wasm32-unknown-unknown` do Rust:

```sh
flutter pub get --enforce-lockfile
flutter build web --release --no-pub --no-web-resources-cdn --wasm --pwa-strategy=none -t lib/flutter/servidor/main_web.dart
rustup target add wasm32-unknown-unknown
(cd rust && cargo build --locked --lib --release --target wasm32-unknown-unknown --config "profile.release.opt-level='s'" --config profile.release.lto=true)
flutter build web --release --no-pub --no-web-resources-cdn --wasm --pwa-strategy=none -t lib/flutter/main_web_cliente.dart -o build/baiacu-web
cp rust/target/wasm32-unknown-unknown/release/nucleo.wasm build/baiacu-web/
```

Gere a imagem para a arquitetura da máquina que vai executá-la (em ARM, use `linux/arm64`):

```sh
docker buildx build --platform linux/amd64 --load -t baiacu-nfse-server:latest -f rust/Dockerfile.servidor .
```

</details>

### Painel de terminal no Linux e no Docker

Com o contêiner em execução, abra o menu na pasta do Compose:

```sh
docker compose exec baiacu baiacu-painel
```

Numa instalação Linux sem contêiner, rode `baiacu-servidor --painel-terminal` com a mesma conta e o mesmo `BAIACU_DADOS` do serviço. O menu pede um usuário de nível 4. As senhas são digitadas sem eco, e cada alteração pede confirmação.

O topo mostra a versão, a situação, as portas e os computadores conectados. As opções ficam em grupos:

- **Servidor**: o **Resumo das configurações** (tudo o que está em uso, organizado por assunto), a situação com as operações recentes, reiniciar e pausar ou retomar a conexão do servidor;
- **Computadores e acesso**: aprovar, liberar, bloquear e excluir computadores, o código de acesso e **Portas e WEB** (a porta dos clientes, o Painel Servidor e o Baiacu Cliente WEB);
- **Dados**: database, senha mestra, backup e restauração, regras de emissão e do Cofre;
- **Manutenção**: logs e versão.

![Resumo das configurações no painel de terminal do servidor, com dados fictícios](assets/images/documentacao/servidor-terminal.png)

O terminal funciona também com o Painel Servidor desativado. A primeira configuração pelo terminal não pede código: quem abre o terminal já administra o Docker do servidor. Para recuperar a conta MASTER de um database existente, use a senha mestra. Com o servidor pausado (**Pausar conexão do servidor**), os computadores se desconectam e não conseguem conectar até a conexão ser retomada, e a sincronização automática do Cofre pausa; os painéis continuam disponíveis. Depois de uma ação que reinicia o servidor, abra o menu de novo.

O backup fica na pasta de dados do servidor. O menu mostra o caminho do ZIP e, para restaurar, aceita um ZIP dentro dela. Use `docker compose cp` para copiar os arquivos.

---

## ❓ Perguntas frequentes

<details>
<summary><b>Quanto custa?</b></summary>
<br>
Nada. O Baiacu NFS-e é gratuito. Se ele facilitar o seu dia, você pode apoiar o projeto com uma doação em criptomoeda, mas é opcional.
</details>

<details>
<summary><b>Meus dados vão para algum servidor?</b></summary>
<br>
Não para servidores de terceiros. Cadastros, notas, certificado e senhas ficam no seu computador, num banco cifrado. Com o Baiacu NFS-e Server, eles ficam no servidor do seu escritório. As notas são enviadas só para o sistema nacional da NFS-e, como em qualquer emissor.
</details>

<details>
<summary><b>Posso testar sem emitir uma nota de verdade?</b></summary>
<br>
Pode. O programa tem o ambiente de testes (homologação) do sistema nacional, onde as notas não têm valor fiscal. Quando estiver seguro, é só mudar para produção.
</details>

<details>
<summary><b>Sou contador. Dá para cuidar de várias empresas?</b></summary>
<br>
Dá. Cada empresa tem o próprio certificado, clientes, numeração e e-mail, e você troca entre elas em um clique.
</details>

<details>
<summary><b>E se a internet cair na hora de emitir?</b></summary>
<br>
A nota fica guardada numa fila de pendentes. Quando a conexão voltar, você envia de lá mesmo, sem refazer nada.
</details>

<details>
<summary><b>Consigo ver as notas que outras empresas emitiram para mim?</b></summary>
<br>
Sim. O Cofre de notas busca no Ambiente Nacional as notas emitidas para o seu CNPJ e guarda tudo junto com as que você emitiu.
</details>

<details>
<summary><b>Como recebo as versões novas?</b></summary>
<br>
O programa procura versão nova sozinho, na frequência que você escolher nas configurações, e atualiza com um clique. Quando uma versão troca o atualizador do programa, como a 1.1.0, a cópia instalada pede uma vez a permissão de administrador do Windows.
</details>

<details>
<summary><b>Dá para usar em vários computadores com os mesmos dados?</b></summary>
<br>
Dá. Instale o <b>Baiacu NFS-e Server</b> num computador do escritório e use o Baiacu no <b>Modo Cliente</b> nos outros, cada pessoa com a própria conta. Veja <a href="#servidor">Baiacu NFS-e Server e Modo Cliente</a>.
</details>

<details>
<summary><b>Várias pessoas usam o mesmo computador. Funciona?</b></summary>
<br>
Funciona. O programa fica protegido, com bancos compartilhados cifrados. Na versão instalada, o serviço **Baiacu NFSe - Dados** abre os bancos sob uma conta virtual própria.
</details>

<details>
<summary><b>Funciona no Mac ou no Linux?</b></summary>
<br>
O Baiacu roda no Windows 10 e 11. O Baiacu NFS-e Server roda no Windows e também no Linux, pelo Docker, e atende os computadores com o Baiacu no Modo Cliente.
</details>

---

## 🤝 Sobre o projeto e como contribuir

O Baiacu NFS-e é um projeto independente e voluntário. **Não há garantia de continuidade**: o programa é oferecido como está, e novas funcionalidades serão implementadas de acordo com a necessidade.

Quer sugerir um ajuste, pedir uma funcionalidade específica ou relatar um problema? Você pode:

- abrir um **chamado** em [Issues](https://github.com/williamlala/baiacu-nfse/issues). É só clicar em **New issue** e descrever o que você precisa (é preciso ter uma conta gratuita no GitHub);
- se você programa, enviar a sua alteração por um [**Pull Request**](https://github.com/williamlala/baiacu-nfse/pulls). Ela é revisada antes de entrar no programa (veja o [guia de contribuição](CONTRIBUTING.md));
- ou escrever direto para **[emissorbaiacu@gmail.com](mailto:emissorbaiacu@gmail.com)**

**Licença.** O código está aberto para leitura e para contribuições, mas não é software livre: você pode usar o programa à vontade (inclusive na empresa), conferir o código e propor melhorias por Pull Request. Não é permitido distribuir cópias nem publicar uma versão independente. Os detalhes estão na [licença](LICENSE.md).

---

## 💜 Apoie o projeto

O Baiacu NFS-e é feito com carinho e distribuído de graça, sem anúncios e sem mensalidade. Se ele economiza o seu tempo, considere uma doação em criptomoeda. Isso ajuda a manter o emissor em dia com as mudanças da NFS-e e da Reforma Tributária.

<table>
  <tr><th></th><th align="left">Moeda</th><th align="left">Rede</th><th align="left">Endereço</th></tr>
  <tr><td><img src="assets/images/cripto_btc.svg" width="28" alt="Bitcoin"></td><td><b>Bitcoin</b> (BTC)</td><td>Bitcoin</td><td><code>bc1qs4r3fpdmahvcm6pxd2r7ctn077ndxzqgn8ntvd</code></td></tr>
  <tr><td><img src="assets/images/cripto_trx.svg" width="28" alt="Tron"></td><td><b>Tron</b> (TRX)</td><td>Tron</td><td><code>TV1YHohhftEayTmh1L63t5kCUqXgWt58K4</code></td></tr>
  <tr><td><img src="assets/images/cripto_eth.svg" width="28" alt="Ethereum"></td><td><b>Ethereum</b> (ETH)</td><td>Ethereum</td><td><code>0xaB91d332f687D03EA45537A8c0fB0BcfedDf0fB1</code></td></tr>
  <tr><td><img src="assets/images/cripto_sol.svg" width="28" alt="Solana"></td><td><b>Solana</b> (SOL)</td><td>Solana</td><td><code>CudVniUfVT5xtihXrDAa7wSr8m9wj416aeLTzD4MweKG</code></td></tr>
  <tr><td><img src="assets/images/cripto_bnb.svg" width="28" alt="BNB"></td><td><b>BNB</b></td><td>BNB Smart Chain (BEP-20)</td><td><code>0xaB91d332f687D03EA45537A8c0fB0BcfedDf0fB1</code></td></tr>
</table>

> ⚠️ Envie cada moeda **somente pela rede indicada**. Uma rede diferente pode fazer a doação se perder.

<sub>© 2026 williamlala. Código-fonte disponível sob a [licença do Baiacu NFS-e](LICENSE.md). O programa inclui o leitor SumatraPDF (GPLv3), OpenSSL (Apache-2.0) e libxml2 (MIT). O layout da DANFSe é baseado no BrazilFiscalReport (LGPL-3.0).</sub>
