# Winget manifests for `openemr-rust`

Windows Package Manager (`winget`) v1.10.0 multi-file manifests for
[`openemr-rust`](https://openemr-rust.github.io) on Windows x64 (`OS1.15`).

**Status:** research work in progress. Not certified, not in production use,
and not for real patient data (`W0.13`).

## Install from this manifest

On Windows with `winget`:

```powershell
winget install --manifest packaging\winget\manifests\o\openemr-rust\openemr-rust\0.5.1\
```

This downloads the SHA-256-pinned `x86_64-pc-windows-msvc.zip` release archive
and registers portable command aliases for `openemr-server`,
`openemr-first-user`, `openemr-migrate`, and `openemr-schema`. The static
`openemr-web` UI build is extracted alongside them under `share\web\`.

## Community catalog status

Submission of `openemr-rust.openemr-rust` to `microsoft/winget-pkgs` (so
`winget install openemr-rust.openemr-rust` works without `--manifest`) is
tracked in `tasks.md` pending the maintainer's public name and trademark
decision (`TRADEMARKS.md`).

## License

GPL-3.0-or-later, matching OpenEMR (`W0.36`).
