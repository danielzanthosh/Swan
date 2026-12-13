# Swan Installer

Cross-platform installers for the Swan CLI (`swan`), compiler (`swanc`), PATH configuration, native C11 toolchain check, and VS Code / Zed editor integrations.

## Windows (PowerShell)

Run locally from a Swan checkout:

```powershell
.\tools\installer\install.ps1
```

Or one-line remote install:

```powershell
irm https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.ps1 | iex
```

Uninstall:

```powershell
.\tools\installer\uninstall.ps1
```

## Linux / macOS

```sh
sh tools/installer/install.sh
```

Or one-line remote install:

```sh
curl -fsSL https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.sh | sh
```

Uninstall:

```sh
sh tools/installer/uninstall.sh
```
