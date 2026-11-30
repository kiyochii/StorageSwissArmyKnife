# `dswk`

CLI em Rust para diagnóstico e testes de armazenamento no Linux. Implementação inicial dos requisitos de [AGENT.MD](AGENT.MD).

## Compilar

Instale Rust estável, um compilador C, `pkg-config` e os arquivos de desenvolvimento de `libudev`. No Ubuntu/Debian, as dependências nativas são:

```sh
sudo apt-get install build-essential pkg-config libudev-dev
cargo build --locked --release
./target/release/dswk --help
```

O executável usa `libudev` e syscalls diretamente. Não executa `lsblk`, `fio`, `hdparm`, `mount` ou `umount` externos. A biblioteca compartilhada `libudev.so.1` precisa estar disponível em execução.

## Comandos

```sh
# Consultas sem escrita na mídia
dswk list
dswk info /dev/sdb
dswk list --json

# Arquivos temporários no diretório de destino; o diretório precisa existir
dswk bench-io /media/usuario/USB --size 256MiB
dswk bench-io /media/usuario/USB --size 256MiB --pattern random
dswk bench-io /media/usuario/USB --size 512MiB --block-size 1MiB --json

# Limite obrigatório: o resultado cobre somente o espaço testado
dswk integrity /media/usuario/USB --size 2GiB --seed 42 --json

# Partição desmontada; requer CAP_SYS_ADMIN
sudo dswk bench-mount /dev/sdb1 --filesystem ext4 --iterations 5
```

Se não instalou o executável no `PATH`, substitua `dswk` por `./target/release/dswk`. `cargo install --path . --locked` é uma opção de instalação.

### Metadados

`list` e `info` consultam `udev`, `sysfs` e `/proc/self/mountinfo` para obter identificadores, fabricante, modelo, serial, transporte, tamanho, blocos físicos/lógicos, partições, filesystems, montagens e espaço disponível. GPT/MBR vêm de udev, com leitura dos cabeçalhos como alternativa quando permitida.

Dados indisponíveis aparecem como `null` no JSON ou `—` no terminal. O espaço livre depende de uma montagem acessível; filesystems desmontados dependem da identificação disponível no banco de udev. Uma tabela MBR é representada como `dos` no JSON, seguindo udev. O programa não tenta desbloquear volumes criptografados.

### Benchmark de I/O

- Escrita seguida de leitura, com `O_DIRECT` e profundidade de fila 1.
- Bloco padrão de 1MiB no modo sequencial ou 4KiB no aleatório; máximo de 8MiB.
- Endereços de memória alinhados a pelo menos 4096 bytes e ao bloco físico informado por sysfs. Tamanho e offsets também devem respeitar o alinhamento. Se o filesystem exigir um alinhamento adicional, o teste falha com o erro do kernel.
- Modo aleatório usa amostragem uniforme com reposição e semente reproduzível. Antes das medições, preenche e sincroniza todo o arquivo, para não medir leituras de lacunas. A preparação escreve mais uma vez o tamanho solicitado.
- MB/s e IOPS usam o tempo das chamadas de I/O, acrescido do `fdatasync` final para escrita. Latência média usa somente as chamadas de I/O. Geração de dados e atualização da barra ficam fora dessas métricas; `wall_seconds` inclui o tempo total da fase.
- MB/s é decimal (1 MB = 1.000.000 bytes); KiB/MiB/GiB são binários.

Não existe fallback silencioso para I/O com cache. Filesystems em memória, como `tmpfs`, são recusados. `O_DIRECT` depende do filesystem e não elimina caches do controlador, da própria mídia ou de um servidor remoto. Não trate resultados em filesystems de rede ou comprimidos como medição isolada do hardware. Veja [open(2)](https://man7.org/linux/man-pages/man2/open.2.html).

### Integridade

Grava um padrão pseudoaleatório determinístico dependente da semente e da posição absoluta, sincroniza o arquivo e relê todos os blocos com I/O direto. Compara cada byte, registra o total de blocos divergentes e o primeiro offset incorreto. Usa dois buffers de 1MiB; o uso de memória não cresce com o tamanho testado.

Um teste bem-sucedido **não certifica a capacidade total da mídia**: cobre somente os bytes solicitados no arquivo temporário. Não verifica arquivos existentes ou áreas ocupadas. Falhas de capacidade e corrupção podem afetar dados existentes em um dispositivo defeituoso, mesmo quando o programa escreve apenas em um arquivo novo.

### Montagem

O benchmark aceita somente partições desmontadas, sem holders (LVM/RAID/device-mapper) e fora de uso como swap. Usa um namespace privado para impedir a propagação das montagens ao host. Cria o ponto temporário em `/tmp`, mede cada syscall com `Instant`, desmonta e limpa o diretório.

As montagens usam `MS_RDONLY | MS_NOSUID | MS_NODEV | MS_NOEXEC`. Para evitar gravações de recuperação, ext4 usa `noload`, XFS usa `norecovery` e Btrfs usa `nologreplay`; vfat/exfat também são aceitos. NTFS continua disponível no diagnóstico, mas ainda não no benchmark de montagem. Em ext4, somente leitura sem `noload` pode gravar o journal, conforme a [documentação do kernel](https://docs.kernel.org/4.20/admin-guide/ext4.html).

Os tempos em nanossegundos representam a duração observada da chamada pelo processo, incluindo escalonamento; não prometem exatidão de um nanossegundo. As iterações não limpam caches globais. Detecção de dispositivos ocupados cobre o namespace visível e não coordena mudanças concorrentes de outros programas/namespaces.

## Proteções e privilégios

- I/O e integridade aceitam somente diretórios, nunca caminhos brutos de dispositivos. Não há modo destrutivo nem implementação de `--danger-zero-drive` nesta versão.
- Os arquivos temporários são privados e anônimos (sem nome persistente), liberados ao fechar o descritor, inclusive em falhas do processo. Arquivos existentes não são abertos para escrita.
- O programa reserva pelo menos 16MiB de espaço livre e rejeita tamanhos inválidos antes do teste. A verificação inicial de espaço não impede que outros processos consumam espaço simultaneamente.
- SIGINT e SIGTERM solicitam cancelamento entre blocos/iterações; chamadas do kernel em andamento precisam retornar. Um ponto de montagem pode restar após SIGKILL ou falha de desmontagem, mas a montagem fica isolada no namespace do processo.
- Montagem requer `CAP_SYS_ADMIN` efetiva, mesmo com UID 0. A ferramenta fornece orientação se a capacidade estiver ausente.
- **Ajuste técnico do RNF03:** `O_DIRECT` em um arquivo regular não exige root ou `CAP_SYS_ADMIN`; exige permissão normal de escrita e suporte do filesystem. Elevar privilégios para esses testes seria desnecessário. Consulte [open(2)](https://man7.org/linux/man-pages/man2/open.2.html).
- O objetivo de memória é RSS abaixo de 30MB: buffers limitados a 8MiB no benchmark e 2MiB na verificação. Listas de dispositivos/montagens e bibliotecas ainda consomem memória; não há limite rígido via `rlimit`.
- Linux >= 4.18 é o alvo da SRS. Não há syscalls obrigatórias mais novas no código da aplicação, mas a compatibilidade com kernels antigos e diferentes versões de libc ainda precisa ser validada em uma matriz de distribuições. Exfat depende de suporte disponível no kernel; kernels antigos podem não oferecê-lo.

## JSON e códigos de saída

`--json` é global, desativa barras e emite um único objeto em stdout:

```json
{
  "schema_version": 1,
  "command": "list",
  "result": []
}
```

Erros de execução usam `{"schema_version":1,"error":{"message":"..."}}`. Erros de sintaxe de argumentos e `--help` seguem a interface padrão do clap em texto. A saída humana respeita `NO_COLOR` e só mostra barras em terminal interativo.

| Código | Significado |
| --- | --- |
| 0 | Operação concluída; verificação íntegra quando aplicável |
| 1 | Erro operacional, de permissão ou cancelamento |
| 2 | Dados divergentes na integridade ou argumentos inválidos |

## Desenvolvimento e validação

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

# Teste adicional que escreve apenas em arquivos temporários (filesystem com O_DIRECT)
DSWK_TEST_DIRECTORY="$PWD" cargo test --locked --test cli -- --ignored
```

Os testes comuns cobrem parsing, limites/alinhamento, padrões determinísticos, corrupção de bytes, capacidade com blocos repetidos, leituras truncadas, mountinfo, JSON e preservação de arquivos existentes. O teste explícito de O_DIRECT cobre escrita/leitura sequencial e aleatória, integridade e limpeza. A CI executa essas verificações em Ubuntu.

O benchmark real de montagem ainda precisa de validação privilegiada com uma partição descartável, incluindo interrupções e falhas de desmontagem. A implementação inicial não deve ser considerada certificada em todos os dispositivos ou kernels.

### Validação inicial (25/09/2026)

Compilado com Rust 1.98.1 em Linux x86_64. `rustfmt`, Clippy com avisos tratados como erros e os 13 testes (incluindo o teste explícito de O_DIRECT em ext4) passaram. A versão release também passou por leitura de metadados, I/O sequencial com bloco máximo de 8MiB, I/O aleatório, integridade, recusa por espaço insuficiente e cancelamento por SIGINT com limpeza e preservação de um arquivo existente. O maior RSS observado nesses processos foi 14.616KiB (aproximadamente 14,3MiB), abaixo do alvo de 30MB para os cenários medidos.

O ambiente não oferece `CAP_SYS_ADMIN`; foi validada a recusa de montagem sem privilégio, sem executar montagens reais. A CI foi configurada no repositório, mas ainda não foi executada no GitHub.

## Estrutura

```text
src/
  main.rs               # execução e códigos de saída
  cli/                  # subcomandos e tamanhos
  metadata/reader.rs    # udev, sysfs, mountinfo e cabeçalhos
  benchmark/io.rs       # métricas e O_DIRECT
  benchmark/mount.rs    # syscalls e namespace privado
  integrity/checker.rs  # escrita e verificação determinística
  storage.rs            # buffers alinhados e arquivos temporários
  output/               # terminal, progresso e JSON
tests/cli.rs            # integração e proteções
```

## Diagnóstico SCSI de armazenamento USB

Os subcomandos SCSI usam `sg3-utils` para consultas e `dumpcap` (Wireshark) para captura. Identifique o disco USB inteiro ou seu dispositivo SCSI genérico. Para observar também as consultas do inventário, inicie a captura em um terminal e execute o scanner em outro, após o início da captura.

```sh
dswk scsi-capture /dev/sdb --seconds 120 --output sessao.pcapng
dswk scsi-scan /dev/sdb --json > inventario.json
```

O comando usa a interface usbmon do barramento e tenta carregar o módulo automaticamente com `modprobe` (pacote `kmod`) se ela estiver ausente. Carregar o módulo exige privilégio, e a captura precisa de acesso à interface. Abra o PCAPNG no Wireshark para inspecionar horários, comandos, dados e respostas. O filtro usa o barramento e o endereço USB da conexão atual. Encerre a captura antes de reconectar o dispositivo, pois o endereço pode mudar ou ser reutilizado. O arquivo inclui tráfego de todas as interfaces do dispositivo e pode conter dados do volume. Perdas no host e limites de captura do usbmon podem deixar transferências incompletas.

O inventário consulta a página VPD 0x00, lê as páginas anunciadas e solicita REPORT SUPPORTED OPERATION CODES. Respostas VPD estão em hexadecimal e os identificadores da lista `pages` são numéricos (128 = 0x80, 131 = 0x83). Cada consulta preserva o código de saída do utilitário e seu diagnóstico. Uma página ausente da lista é **não anunciada**. Se a página 0x00 falhar, a cobertura VPD fica indeterminada.

### Batelada em uma partição USB

Compile com `cargo build --release`. Escolha uma partição USB de teste desmontada
e informe o tipo do sistema de arquivos. O exemplo usa ext4 e grava os resultados
no diretório atual.

```sh
sudo ./target/release/dswk batch /dev/sdX1 --filesystem ext4 --low
```

| Perfil | Ciclos de montagem e desmontagem | Tamanho do arquivo por teste |
|---|---:|---:|
| `--low` | 3 | 8 MiB |
| `--medium` | 10 | 64 MiB |
| `--high` | 30 | 256 MiB |

Cada execução inicia o dumpcap filtrado pelo endereço USB, coleta metadados,
consulta os opcodes e valida o código e o comprimento das páginas VPD
anunciadas. Se o dispositivo rejeitar uma página VPD, a falha fica registrada
e os demais testes prosseguem. Após os ciclos somente leitura, o programa monta a mesma partição
com escrita em um namespace privado. Executa I/O direto sequencial e aleatório
e verifica a integridade em arquivos temporários. O volume precisa comportar
o arquivo do perfil mais a reserva de 16 MiB. A batelada requer as permissões
e ferramentas de `bench-mount`, `scsi-scan` e `scsi-capture`.

Use `--output DIRETÓRIO` para escolher uma pasta existente fora da partição
testada. Cada execução cria uma subpasta exclusiva com relatórios JSON,
`scsi.pcapng` (primeiros 256 bytes por transferência), `tempos.svg` com as
durações em segundos e `montagens.svg` com os tempos por ciclo em milissegundos.
A janela de captura e o total incluem as operações individuais. Em caso de
falha, consulte `resumo.json` e os artefatos das etapas concluídas.
