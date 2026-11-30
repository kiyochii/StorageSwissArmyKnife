# dswk

Ferramenta de linha de comando para Linux. Use o `dswk` para identificar discos e partições, medir a velocidade de leitura e escrita, verificar a integridade dos dados gravados e diagnosticar dispositivos USB.

## Instalação

Com Rust estável e Cargo instalados, execute na pasta do projeto. Em Debian ou Ubuntu, o primeiro comando instala as dependências de compilação.

```sh
sudo apt-get install build-essential pkg-config libudev-dev
cargo build --release --locked
./target/release/dswk --help
```

Os exemplos abaixo usam o executável gerado nessa pasta. Para consultar as opções de um comando, use `./target/release/dswk <comando> --help`.

## Identificar o dispositivo

Comece com `list`. Confira o modelo, o tamanho e o ponto de montagem para escolher o destino. Nos exemplos, substitua `/dev/sdX` pelo disco, `/dev/sdX1` pela partição e `/media/usuario/USB` pelo diretório onde o volume está montado.

```sh
./target/release/dswk list
./target/release/dswk info /dev/sdX
```

Essas consultas apenas leem informações. Para salvar o resultado de qualquer comando, acrescente `--json`, como em `./target/release/dswk list --json > discos.json`.

## Medir desempenho e verificar integridade

Escolha um diretório existente no volume montado, com permissão de escrita e suporte a I/O direto (`O_DIRECT`). Os dois comandos criam um arquivo temporário e precisam de espaço livre para o tamanho indicado mais 16 MiB de reserva.

```sh
./target/release/dswk bench-io /media/usuario/USB --size 256MiB
./target/release/dswk bench-io /media/usuario/USB --size 256MiB --pattern random
./target/release/dswk integrity /media/usuario/USB --size 2GiB
```

`bench-io` mede escrita e leitura em MB/s, operações por segundo (IOPS) e latência média. O primeiro exemplo usa acesso sequencial e o segundo, aleatório.

`integrity` grava e relê a quantidade indicada em `--size`, em múltiplos de 1 MiB. O resultado cobre apenas os bytes testados. Se suspeitar de defeito ou capacidade adulterada, faça uma cópia dos dados importantes antes de gravar na mídia.

## Medir o tempo de montagem

Use uma partição desmontada e informe seu sistema de arquivos. O teste requer `CAP_SYS_ADMIN` e mede ciclos de montagem somente leitura e desmontagem. Aceita `ext4`, `vfat`, `exfat`, `btrfs` e `xfs`.

```sh
sudo ./target/release/dswk bench-mount /dev/sdX1 --filesystem ext4 --iterations 5
```

## Diagnosticar um dispositivo USB

`scsi-scan` usa `sg3-utils` para consultar as páginas de identificação (VPD) e os comandos SCSI anunciados pelo dispositivo. `scsi-capture` usa `dumpcap` (Wireshark) e precisa de acesso à interface `usbmon`. Se o módulo precisar ser carregado, a ferramenta usa `modprobe` (pacote `kmod`).

Para registrar as consultas, inicie a captura em um terminal e escolha um nome de arquivo novo.

```sh
sudo ./target/release/dswk scsi-capture /dev/sdX --seconds 120 --output sessao.pcapng
```

Com a captura em andamento, execute o inventário em outro terminal.

```sh
sudo ./target/release/dswk scsi-scan /dev/sdX --json > inventario.json
```

Abra o arquivo `.pcapng` no Wireshark. A captura pode incluir dados do volume. Encerre-a antes de reconectar o dispositivo, pois o endereço USB pode mudar.

## Executar todos os testes em uma partição USB

`batch` reúne a captura USB, o inventário SCSI e os testes de montagem, desempenho e integridade. Use uma partição USB de teste desmontada. Após os ciclos de montagem somente leitura, a ferramenta monta a partição com escrita para os testes em arquivos temporários.

```sh
sudo ./target/release/dswk batch /dev/sdX1 --filesystem ext4 --low --output .
```

| Perfil | Ciclos de montagem e desmontagem | Arquivo por teste |
| --- | ---: | ---: |
| `--low` | 3 | 8 MiB |
| `--medium` | 10 | 64 MiB |
| `--high` | 30 | 256 MiB |

Em `--output`, indique um diretório existente fora da partição testada. O exemplo usa a pasta atual. Cada execução cria uma subpasta com os relatórios JSON, a captura e os gráficos de tempo. Consulte `resumo.json` para ver o resultado ou identificar a etapa que falhou.
