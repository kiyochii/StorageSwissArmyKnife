# Software Requirements Specification (SRS)
## Project: Storage Swiss Army Knife (`ssak`)

---

### 1. Visão Geral
O **Storage Swiss Army Knife (`ssak`)** é uma ferramenta de linha de comando (CLI) de alta performance desenvolvida em Rust para sistemas Linux. Seu objetivo é consolidar a leitura detalhada de metadados de hardware, benchmarks de tempo de montagem/desmontagem de partições, testes de I/O de velocidade/latência de mídias de armazenamento (SSDs, NVMe, USB, cartões SD) e verificação de integridade/falsificação de capacidade.

---

### 2. Requisitos Funcionais (RF)

#### **RF01 — Extração e Diagnóstico de Metadados de Hardware**
* **RF01.1:** Ler identificadores nativos via `udev` e `sysfs`: `Vendor ID`, `Product ID`, `Vendor Name`, `Model Name` e `Serial Number`.
* **RF01.2:** Identificar o tipo de barramento de transporte (`USB`, `NVMe`, `SATA`, `MMC/SD`).
* **RF01.3:** Listar partições associadas, pontos de montagem ativos e sistemas de arquivos identificados (`ext4`, `vfat`, `exfat`, `ntfs`, `btrfs`, etc.).
* **RF01.4:** Exibir tamanho total do dispositivo, espaço disponível e o tipo da tabela de partição (`GPT` ou `MBR`).

#### **RF02 — Benchmark de Montagem / Desmontagem (Mount/Umount)**
* **RF02.1:** Medir com a maior precisão possível o tempo consumido pelo Kernel Linux ao executar as chamadas de sistema (`syscalls`) de `mount` e `umount`.
* **RF02.2:** Gerenciar automaticamente pontos de montagem temporários em diretórios voláteis (`/tmp`) sem deixar resíduos no sistema hospedeiro.
* **RF02.3:** Detectar e tratar exceções operacionais (e.g., dispositivo ocupado, permissões insuficientes, sistema de arquivos corrompido).

#### **RF03 — Benchmark de Desempenho de I/O**
* **RF03.1 (I/O Direto):** Executar testes sequenciais e aleatórios de leitura e escrita utilizando a flag `O_DIRECT` para ignorar o *Page Cache* da memória RAM e medir a taxa real da mídia em $MB/s$.
* **RF03.2 (Métricas Adicionais):** Calcular Operações de E/S por Segundo (IOPS) e latência média em blocos configuráveis (4 KB para I/O aleatório; 1 MB para I/O sequencial).
* **RF03.3 (Interface Visual):** Exibir barras de progresso interativas em tempo real durante o ciclo de execução dos testes.

#### **RF04 — Teste de Integridade e Falsificação de Capacidade**
* **RF04.1:** Escrever dados com padrão pseudo-aleatório gerado via semente determinística até o limite especificado pelo usuário.
* **RF04.2:** Reler os blocos salvos e validar a integridade via verificação de semente/hash para identificar mídias com capacidade adulterada (pendrives/cartões falsos).

#### **RF05 — Formatos de Exportação e Saída**
* **RF05.1:** Renderizar relatórios amigáveis no terminal com suporte a cores, destaques e tabelas.
* **RF05.2:** Suportar a flag `--json` para exportação estruturada de resultados, permitindo integração com fluxos de CI/CD e automação.

---

### 3. Requisitos Não-Funcionais (RNF)

* **RNF01 — Integridade dos Dados:** Por padrão, todos os testes de I/O devem ser não-destrutivos, atuando em arquivos temporários dentro da estrutura de arquivos montada. Testes destrutivos em blocos brutos (`/dev/sdX`) devem exigir confirmação explícita via flag (ex: `--danger-zero-drive`).
* **RNF02 — Eficiência de Recursos:** O consumo de memória RAM da aplicação não deve exceder 30 MB. Alocações de memória para buffers de I/O direto devem respeitar o alinhamento de bloco físico (512 B / 4096 B).
* **RNF03 — Validação de Privilégios:** O programa deve verificar se possui capacidades de superusuário (`CAP_SYS_ADMIN` ou execução via `root`) antes de disparar rotinas de montagem/I/O direto, fornecendo orientações claras ao usuário em caso de permissão negada.
* **RNF04 — Autonomia de Dependências:** O binário compilado deve interagir diretamente com o kernel e syscalls Linux, sem requerer a presença prévia de utilitários externos como `hdparm`, `fio` ou `lsblk`.
* **RNF05 — Compatibilidade:** Suporte garantido para distribuições Linux com Kernel $\ge 4.18$.

---

### 4. Arquitetura de Software e Stack Técnica

| Categoria | Crate Rust / Lib | Função no Projeto |
| :--- | :--- | :--- |
| **Parsing de CLI** | `clap` (`derive`) | Interface de linha de comando, argumentos e subcomandos |
| **Metadados de Dispositivo** | `udev` | Leitura da árvore de dispositivos via `libudev` |
| **Syscalls Linux** | `nix` / `libc` | Abstração segura para chamadas `mount`, `umount`, `open` (`O_DIRECT`) |
| **Alinhamento de Memória** | `aligned-vec` | Buffers de memória alinhados a blocos de disco para Direct I/O |
| **Interface Visual** | `indicatif` + `comfy-table` | Barras de progresso e exibição em tabelas formatadas |
| **Serialização** | `serde` + `serde_json` | Exportação de dados e relatórios no formato JSON |

---

### 5. Estrutura de Arquivos do Projeto

```text
ssak/
├── Cargo.toml
├── README.md
└── src/
    ├── main.rs                 # Ponto de entrada e parsing da CLI
    ├── cli/                    # Definição dos subcomandos e argumentos
    │   └── mod.rs
    ├── metadata/               # Coleta de informações via udev e sysfs
    │   ├── mod.rs
    │   └── reader.rs
    ├── benchmark/              # Motores de teste de desempenho
    │   ├── mod.rs
    │   ├── io.rs               # Testes de velocidade/IOPS com O_DIRECT
    │   └── mount.rs            # Medição de tempo de montagem
    ├── integrity/              # Algoritmo de verificação de mídias falsas
    │   └── checker.rs
    └── output/                 # Formatadores de apresentação (Console / JSON)
        ├── console.rs
        └── json.rs
```
