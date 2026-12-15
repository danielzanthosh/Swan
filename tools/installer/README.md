# Swan Installer

Cross-platform installers and maintenance scripts for the Swan CLI (`swan`), compiler (`swanc`), PATH configuration, native C11 toolchain check, and VS Code / Zed editor integrations.

The default install locations are `%LOCALAPPDATA%\swan` on Windows and `~/.swan` on Linux/macOS.

## Windows (PowerShell)

Install:

```powershell
irm https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.ps1 | iex
```

Update:

```powershell
irm https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/update.ps1 | iex
```

Uninstall:

```powershell
irm https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/uninstall.ps1 | iex
```

Run the files locally from a Swan checkout:

```powershell
.\tools\installer\install.ps1
.\tools\installer\update.ps1
.\tools\installer\uninstall.ps1
```

Optional custom install directory:

```powershell
.\tools\installer\update.ps1 -Prefix "D:\Tools\Swan"
.\tools\installer\uninstall.ps1 -Prefix "D:\Tools\Swan"
```

## Linux / macOS

Install:

```sh
curl -fsSL https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.sh | sh
```

Update:

```sh
curl -fsSL https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/update.sh | sh
```

Uninstall:

```sh
curl -fsSL https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/uninstall.sh | sh
```

Run the files locally from a Swan checkout:

```sh
sh tools/installer/install.sh
sh tools/installer/update.sh
sh tools/installer/uninstall.sh
```

Optional custom install directory:

```sh
sh tools/installer/update.sh --prefix "$HOME/tools/swan"
sh tools/installer/uninstall.sh --prefix "$HOME/tools/swan"
```

The uninstaller removes the Swan binaries, its PATH entry added by the installer, and the Swan VS Code extension. It removes the Zed integration only when it is an installer-created link, and does not delete Swan projects or source checkouts.
