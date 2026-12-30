# JSON 格式

> <sub>本文档由 Anthropic 的 Claude Opus 5.6 生成。</sub>

`plan`、`fetch` 和 `updates` 使用 `--json` 时，向标准输出写入一行 JSON。提示和错误信息写入标准错误。

`format` 是格式的版本，目前为 `1`。已有字段的含义改变时，这个数字会增加；增加新的字段时，它保持不变，因此请忽略你不认识的字段。

## 安装计划

`plan` 和 `fetch` 输出同一种内容，`fetch` 还会把它保存为目录中的 `plan.json`：

```json
{
  "format": 1,
  "id": "bdb849ee7d4e19dd517174fc961a8961f8730c9d2e002dd7cae391a06b03ff71",
  "vaur": true,
  "download": 345372,
  "sandbox": true,
  "asdeps": false,
  "rebuild": false,
  "names": ["caffeine-ng"],
  "current": [{ "name": "python-ewmh", "version": "0.1.6-8" }],
  "mark": [{ "name": "python-ewmh", "version": "0.1.6-8" }],
  "repository": [
    { "repo": "extra", "name": "scdoc", "version": "1.11.5-1", "size": 15525, "for": "build" }
  ],
  "aur": [
    {
      "base": "caffeine-ng",
      "version": "4.3.2-2",
      "moving": false,
      "url": "https://vaur.butterfly.so/caffeine-ng.git",
      "commit": "e73d0950f8156320996ce22950e9b47a855a5f85",
      "verdict": "safe",
      "danger": 0,
      "reason": "",
      "packages": [{ "name": "caffeine-ng", "for": "asked" }],
      "needs": ["python-pulsectl"],
      "files": [{ "path": "PKGBUILD", "size": 1542, "runs": false }]
    }
  ],
  "remove": [{ "name": "caffeine", "version": "2.9-1", "by": "caffeine-ng", "automatic": false }],
  "left": [{ "name": "no-such-package", "error": { "kind": "missing", "names": ["no-such-package"] } }],
  "choices": [
    {
      "need": "opengl-driver",
      "by": "libglvnd",
      "from": [
        { "repo": "extra", "name": "mesa", "version": "1:26.3.3-1", "votes": 0 },
        { "repo": "extra", "name": "nvidia-utils", "version": "620.85.02-1", "votes": 0 }
      ]
    }
  ],
  "unchecked": []
}
```

| 字段 | 含义 |
|---|---|
| `id` | 安装计划和全部构建文件的校验值，可以传给 `simaur install --from 目录 --id` |
| `vaur` | 是否查询 VAUR 的判定。使用 `--no-vaur` 时为 `false`，这时 `verdict` 都是 `unknown` |
| `download` | 需要从软件库下载的字节数 |
| `sandbox` | 是否在沙盒中构建 |
| `asdeps` | 请求安装的软件包是否标记为依赖。更新时也是 `true`，已安装的软件包保留原来的标记 |
| `rebuild` | 是否重新构建已安装的 AUR 软件包 |
| `names` | 请求安装的名称，不包含跳过的软件包 |
| `current` | 其中已安装并且无需更新的软件包 |
| `mark` | `current` 中目前标记为依赖、将要标记为单独指定安装的软件包。如果 `asdeps` 为 `true`，它是 `current` 中目前只用于另一个构建、将要保留的软件包 |
| `repository` | 要从软件库安装的软件包，`size` 是需要下载的字节数 |
| `aur` | 要从 AUR 安装的软件包，按构建顺序排列，每一项是一个软件包基础 |
| `remove` | 因为与 `by` 冲突而要移除的已安装软件包。如果 `automatic` 为 `false`，请先让用户确认，然后在安装时使用 `--replace`。如果它为 `true`，`by` 在软件库中声明替代这个软件包，或者两者来自同一份构建文件 |
| `left` | 使用 `--keep-going` 时跳过的软件包，`error` 的格式见[错误](#错误) |
| `choices` | 可以由多个软件包提供的依赖。`by` 是需要它的软件包，如果它是你请求安装的名称，就是空字符串。`from` 的第一项是计划选用的软件包，其余的可以用 `--prefer` 选择。AUR 中的软件包 `repo` 为 `aur`，`votes` 是票数 |
| `unchecked` | `current` 中由于无法连接 AUR 而未检查是否有新版本的软件包 |

`for` 表示软件包的用途：

- `asked`：你请求安装的软件包。
- `needed`：运行时需要的依赖。
- `build`：只用于构建，完成后移除。如果 `sandbox` 为 `true`，`aur` 中的这类软件包不会安装到系统中。

`aur` 中的其他字段：

| 字段 | 含义 |
|---|---|
| `version` | 构建文件中的版本 |
| `moving` | 从上游的最新提交构建，实际版本在构建时确定，通常是 `-git` 软件包 |
| `url`、`commit` | 构建文件所在的 Git 仓库和提交 |
| `verdict` | VAUR 的判定：`safe`（安全）、`unsafe`（不安全）、`new`（尚未审查）、`unknown`（没有判定，因为 VAUR 无法访问或者没有返回有效的内容） |
| `danger`、`reason` | 判定为不安全时的危险等级（1 到 10）和原因，否则为 `0` 和空字符串 |
| `needs` | 构建或运行时需要的软件包基础，它们也在 `aur` 中。你可以用它显示依赖关系 |
| `files` | 全部构建文件，`runs` 表示文件可执行 |

### 修改历史

使用 `--history` 时，`aur` 的每一项还包含构建文件的修改历史和 AUR 中的信息，可以在审查时参考：

```json
{
  "history": {
    "count": 42,
    "changes": [{ "id": "e73d0950f8156320996ce22950e9b47a855a5f85", "time": 1766700000, "name": "someone", "mail": "someone@example.org", "subject": "upgpkg: 4.3.2-2" }],
    "recent": "commit e73d0950f8156320996ce22950e9b47a855a5f85\n…",
    "since": { "version": "4.3.1-1", "sure": true, "diff": "diff --git a/.SRCINFO b/.SRCINFO\n…", "cut": false }
  },
  "about": { "Name": "caffeine-ng", "NumVotes": 71, "Maintainer": "someone", "FirstSubmitted": 1395000000 }
}
```

| 字段 | 含义 |
|---|---|
| `count` | 提交总数 |
| `changes` | 全部提交，最新的在前，最多 1000 个。`time` 是 Unix 时间，单位为秒 |
| `recent` | 最近 3 个提交的说明和改动，最多 48 KiB |
| `since` | 与已安装版本相比的改动，最多 48 KiB，`cut` 表示后面的内容已省略。如果软件包没有安装、没有改动或者无法确定，它就是 `null` |
| `sure` | 历史中有已安装的版本。如果为 `false`，`diff` 就从构建已安装的软件包之前的最后一个提交开始 |
| `about` | AUR 返回的软件包信息，字段由 [AUR 的接口](https://aur.archlinux.org/rpc/swagger)决定。如果无法连接 AUR，它就是 `null` |

历史来自 `url` 中的仓库。VAUR 的仓库只包含它收录之后的提交。`plan.json` 不包含这些内容，它们也不影响 `id`。

## 可更新的软件包

```json
{
  "format": 1,
  "vaur": true,
  "updates": [
    { "name": "yay-bin", "old": "13.0.0-1", "new": "13.1.0-1", "moving": false, "ignored": false, "verdict": "safe", "danger": 0, "reason": "" }
  ],
  "missing": ["my-package"]
}
```

- `vaur` 与安装计划中的含义相同。
- `moving` 为 `true` 时，上游有新的提交，`new` 是构建文件中的版本，可能与 `old` 相同。
- `ignored` 表示软件包在 `pacman.conf` 的 `IgnorePkg` 中，`simaur update` 不会更新它。
- `missing` 是已安装、但是软件库和 AUR 中都没有的软件包。

## 错误

出错时输出以下内容，退出代码见[命令](command.md#退出代码)：

```json
{ "format": 1, "error": { "kind": "missing", "names": ["no-such-package"] } }
```

| `kind` | `names` 的内容 | 退出代码 |
|---|---|---|
| `missing` | 不存在的软件包 | 4 |
| `needs` | 找不到的依赖、需要它的软件包 | 6 |
| `cycle` | 构建时互相依赖的软件包 | 6 |
| `arch` | 不支持当前处理器架构的软件包 | 6 |
| `conflict` | 互相冲突的两个软件包 | 6 |
| `breaks` | 安装后依赖会被破坏的已安装软件包 | 6 |
| `removes` | 需要移除其他软件包的软件包、要移除的已安装软件包。只在使用 `--yes` 时出现 | 16 |
| `outdated` | 需要先更新的软件包，可能为空 | 13 |
| `recipe` | 构建文件无效的软件包基础 | 15 |
| `offline` | 空 | 7 |
| `server` | 没有返回有效内容的服务器 | 7 |
| `sandbox` | 空 | 14 |
| `many` | 空。一个安装计划最多包含 200 个 AUR 软件包基础 | 1 |
| `space` | 空 | 11 |
| `stopped` | 空 | 130 |
| `other` | 错误信息 | 1 |
