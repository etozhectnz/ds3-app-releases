# Файлы драйверов

Подписанные файлы Nefarius Software Solutions без изменений. Каталоги `.cat` подписаны Microsoft (Windows Hardware Compatibility Publisher). Не редактировать и не менять окончания строк: подпись сломается.

| Папка | Версия | Взято из |
| --- | --- | --- |
| `dshidmini` | 3.28.0.2524 | [DsHidMini setup-v3.28.0](https://github.com/nefarius/DsHidMini/releases/tag/setup-v3.28.0), MSI, SHA-256 `3ec1dd2044ac87a1dde0f333569f292827f49c1382b6f620723b3c46153782ad` |
| `igfilter` | 1.3.0.0 | тот же MSI |
| `vigembus` | 1.21.442.0 (релиз 1.22.0) | [ViGEmBus v1.22.0](https://github.com/nefarius/ViGEmBus/releases/tag/v1.22.0), EXE, SHA-256 `89220a7865076b342892f98865f3499fb7c4cfd673159e89d352c360fd014c6a` |

Контрольные суммы каждого файла записаны в `src/bundle.rs`, их сверяют тест и сама программа перед установкой. Лицензии лежат рядом с файлами. `dshidmini/ARM64` нужен только потому, что на него ссылается INF.
