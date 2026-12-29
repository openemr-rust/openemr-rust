# Winget manifests for `openemr-rust`

Windows Package Manager (`winget`) v1.28.0 multi-file manifests for
[`openemr-rust`](https://openemr-rust.github.io) on Windows x64 (`OS1.15`).

**Status:** research work in progress. Not certified, not in production use,
and not for real patient data (`W0.13`).

## Install from this manifest

On Windows with `winget`:

```powershell
winget install --manifest packaging\winget\manifests\o\openemr-rust\openemr-rust\0.5.2\
```

This downloads the SHA-256-pinned `x86_64-pc-windows-msvc.zip` release archive
and registers portable command aliases for `openemr-server`,
`openemr-first-user`, `openemr-migrate`, and `openemr-schema`. The static
`openemr-web` UI build is extracted alongside them under `share\web\`.

## Community catalog status

The community catalog identifier is `openemr-rust.openemr-rust`.
Use the local manifest above until the package appears in
`winget search --id openemr-rust.openemr-rust --exact --source winget`.
Submission and review are tracked in [tasks.md](../../tasks.md).

## License

GPL-3.0-or-later, matching OpenEMR (`W0.36`).
