# e2e 说明

- e2e 已改为**同机双进程**模式（不再使用 Docker）：见 `cargo test -p hub-p2p --test p2p_e2e -- --ignored`。
- 原 `Dockerfile.e2e` / `docker-compose.e2e.yml`（Docker 双容器方案）已删除——国内拉镜像失败且冷编译过慢。
- 根目录遗留的 `docker-compose.yml` 与本 e2e 无关（历史文件，未删除）。
