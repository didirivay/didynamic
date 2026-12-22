# Kunci rilis Android

Folder ini menyimpan kunci tanda tangan APK. Kecuali berkas ini, isinya tidak pernah masuk Git.

- `didynamic-release.jks`: keystore
- `signing.properties`: `storePassword`, `keyAlias`, `keyPassword`

Simpan cadangan keduanya di tempat aman. Tanpa kunci yang sama, APK versi baru tidak bisa memperbarui APK yang sudah terpasang.
