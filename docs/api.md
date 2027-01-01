# TechLeague API — Kontrak v1

Status: **aktif** (2026-12-18). Implementasi backend wajib mengikuti dokumen ini; perubahan kontrak harus memperbarui dokumen ini dan `progress.md`.
Penyimpanan: PostgreSQL — lihat `backend/migrations/`.

## Konvensi umum
- **Base path**: `/api/v1`. Semua request/response `application/json; charset=utf-8` (kecuali `204`).
- **Field JSON**: `camelCase`. Kolom database `snake_case` (dipetakan di backend).
- **ID**: UUID string. ID tidak valid di path → `400 VALIDATION_ERROR`.
- **Waktu**: ISO 8601 UTC dengan `Z`, mis. `2026-12-18T09:30:00Z`.
- **Uang**: integer rupiah tanpa desimal (`bigint`, mis. `670000`).
- **Isolasi toko**: semua resource terautentikasi dibatasi ke `store_id` milik user. Resource milik toko lain → `404 NOT_FOUND` (bukan `403`, agar tidak membocorkan keberadaan).
- **Body maksimum**: 1 MB → `413 PAYLOAD_TOO_LARGE`. Konten bukan JSON → `400 VALIDATION_ERROR`.
- **Bahasa pesan**: `error.message` dan `error.fields.*` berbahasa Indonesia.

### Autentikasi
- **Jalur Axum aktif** (binary utama): access token JWT HS256 berumur pendek (default **15 menit** via `JWT_TTL_MINUTES`) + refresh session cookie `scm_refresh`; lihat bagian **Endpoint AuthN & User Management (AXUM-06)** di bawah.
- **Jalur legacy server sinkron** (store-scoped, dipertahankan untuk test): register/login mengembalikan token opaque (hanya ditampilkan sekali); server menyimpan hash token di `user_sessions.token_hash`. Masa berlaku token legacy: **30 hari** sejak dibuat. Logout legacy mencabut token (`revoked_at`).
- Password disimpan sebagai hash Argon2id (Axum) atau hash sesuai implementasi legacy, tidak pernah plaintext.

### Format error
```json
{
  "error": {
    "code": "VALIDATION_ERROR",
    "message": "Data yang dikirim belum valid.",
    "fields": { "email": "Format email tidak valid." }
  }
}
```
`fields` opsional, hanya untuk error validasi per-field.

| HTTP | `error.code` | Kapan |
| --- | --- | --- |
| 400 | `VALIDATION_ERROR` | JSON/field/query/path tidak valid |
| 401 | `UNAUTHENTICATED` | Token tidak ada/kedaluwarsa/dicabut |
| 401 | `INVALID_CREDENTIALS` | Login gagal (pesan generik, jangan bocorkan mana yang salah) |
| 403 | `FORBIDDEN` | User tidak berhak atas aksi (mis. bukan `owner`) |
| 404 | `NOT_FOUND` | Resource tidak ada / bukan milik toko user |
| 409 | `CONFLICT` | Duplikat (email, SKU, orderNumber, SOP/inspection terkait) |
| 409 | `INVALID_TRANSITION` | Perubahan status tidak diizinkan |
| 409 | `INSUFFICIENT_STOCK` | Stok tidak cukup saat pengurangan |
| 413 | `PAYLOAD_TOO_LARGE` | Body > 1 MB |
| 415 | `UNSUPPORTED_MEDIA_TYPE` | `Content-Type` bukan JSON pada request ber-body |
| 500 | `INTERNAL_ERROR` | Kesalahan server; detail internal tidak dikirim ke client |

### Pagination
Query list: `page` (default `1`, ≥ 1), `limit` (default `20`, 1–100). Nilai di luar rentang → `400 VALIDATION_ERROR`.
Response list:
```json
{ "data": [/* ... */], "meta": { "page": 1, "limit": 20, "total": 42 } }
```

### CORS
- Origin yang diizinkan berasal dari `ALLOWED_ORIGINS` (dipisah koma, tanpa wildcard/path).
- `APP_ENV=development` (default): default origin Vite dev `http://localhost:5173`, `http://127.0.0.1:5173`; `COOKIE_SECURE` default `false`.
- `APP_ENV=production`: `ALLOWED_ORIGINS` wajib diisi eksplisit, origin localhost/loopback ditolak, dan `COOKIE_SECURE=true` wajib. Konfigurasi development dan production tidak tercampur.
- Preflight `OPTIONS` dari origin terdaftar → `204` dengan `Access-Control-Allow-Origin` persis origin tersebut, `Access-Control-Allow-Credentials: true`, `Access-Control-Allow-Methods`, `Access-Control-Allow-Headers` (termasuk `Authorization`, `Content-Type`), dan `Vary: Origin`. Origin tidak terdaftar → `403` tanpa header allow-origin.
- Jangan `Access-Control-Allow-Origin: *` untuk endpoint ber-auth/rahasia.

### Ringkasan endpoint
| Method | Path | Auth | Ringkasan |
| --- | --- | --- | --- |
| GET | `/health` | – | Health check |
| GET | `/store-categories` | – | Daftar kategori toko |
| POST | `/auth/register` | – | Daftar pemilik + toko |
| POST | `/auth/login` | – | Login |
| POST | `/auth/logout` | ✔ | Cabut token |
| GET | `/auth/me` | ✔ | User + toko saat ini |
| GET | `/dashboard` | ✔ | Statistik ringkas + daftar todo |
| GET | `/products` | ✔ | Daftar produk |
| POST | `/products` | ✔ | Buat produk |
| GET | `/products/{id}` | ✔ | Detail produk |
| PATCH | `/products/{id}` | ✔ | Ubah produk |
| GET | `/inventory` | ✔ | Daftar stok |
| POST | `/inventory/{productId}/movements` | ✔ | Sesuaikan stok |
| GET | `/inventory/{productId}/movements` | ✔ | Riwayat pergerakan stok |
| GET | `/orders` | ✔ | **Legacy server sinkron** (bukan runtime Axum aktif): daftar pesanan |
| POST | `/orders` | ✔ | **Legacy server sinkron**: buat pesanan |
| GET | `/orders/{id}` | ✔ | **Legacy server sinkron**: detail pesanan |
| PATCH | `/orders/{id}` | ✔ | **Legacy server sinkron**: ubah status/pembayaran/catatan |
| GET | `/qc-sops` | ✔ | Daftar SOP QC |
| POST | `/qc-sops` | ✔ | Buat SOP QC |
| GET | `/qc-sops/{id}` | ✔ | Detail SOP QC + item |
| PATCH | `/qc-sops/{id}` | ✔ | Ubah SOP QC |
| GET | `/qc-inspections` | ✔ | Daftar inspeksi QC |
| POST | `/qc-inspections` | ✔ | Mulai inspeksi QC |
| GET | `/qc-inspections/{id}` | ✔ | Detail inspeksi + checklist |
| PATCH | `/qc-inspections/{id}` | ✔ | Isi checklist / selesaikan inspeksi |
| POST | `/qc-inspections/{id}/reinspect` | ✔ | Buat inspeksi ulang dari yang gagal |
| GET | `/stores/{storeId}` | anggota toko | Detail toko + role toko (`owner`/`staff`, AXUM-07/09; non-member `404`) |
| PATCH | `/stores/{storeId}` | owner toko | Ubah nama toko (AXUM-07/09; non-member `404`) |
| POST | `/stores` | user terautentikasi | Buat toko + membership `owner` + default finansial secara atomik (AXUM-10) |
| GET | `/stores/{storeId}/orders` | anggota toko | Daftar pesanan toko + ringkasan `paymentAccount` (AXUM-10/FIN-06; nested `storeId`) |
| POST | `/stores/{storeId}/orders` | owner toko | Buat pesanan dengan `paymentAccountId` wajib (AXUM-10/FIN-06) |
| GET | `/stores/{storeId}/orders/{orderId}` | anggota toko | Detail pesanan + `paymentAccount` (AXUM-10/FIN-06) |
| PATCH | `/stores/{storeId}/orders/{orderId}` | owner toko | Ubah status/pembayaran/catatan/akun pembayaran + efek stok/finansial (AXUM-10/FIN-06) |
| GET | `/stores/{storeId}/fixed-expense-templates` | anggota toko | Daftar template pengeluaran tetap (FIN-03A) |
| POST | `/stores/{storeId}/fixed-expense-templates` | anggota toko | Buat template pengeluaran tetap (FIN-03A) |
| GET | `/stores/{storeId}/fixed-expense-templates/{templateId}` | anggota toko | Detail template pengeluaran tetap (FIN-03A) |
| PATCH | `/stores/{storeId}/fixed-expense-templates/{templateId}` | anggota toko | Ubah konfigurasi template untuk reminder yang belum terbentuk (FIN-03A) |
| POST | `/stores/{storeId}/fixed-expense-templates/{templateId}/activate` | anggota toko | Aktifkan kembali template dengan Continue Recurrence (FIN-03A) |
| POST | `/stores/{storeId}/fixed-expense-templates/{templateId}/deactivate` | anggota toko | Nonaktifkan generation template tanpa mengubah reminder lama (FIN-03A) |
| GET | `/stores/{storeId}/fixed-expense-reminders` | anggota toko | Generate on-demand + daftar reminder (FIN-03A) |
| GET | `/stores/{storeId}/fixed-expense-reminders/{reminderId}` | anggota toko | Detail reminder (FIN-03A) |
| POST | `/stores/{storeId}/fixed-expense-reminders/{reminderId}/confirm` | anggota toko | Konfirmasi pembayaran + buat expense/cash outflow atomik (FIN-03A) |
| GET | `/stores/{storeId}/financial-accounts` | anggota toko | Daftar akun finansial toko + filter `isActive` (FIN-05) |
| POST | `/stores/{storeId}/financial-accounts` | owner toko | Buat akun finansial toko (`cash`/`bank`/`ewallet`) (FIN-05) |
| GET | `/stores/{storeId}/financial-categories` | anggota toko | Daftar kategori finansial toko + filter `transactionType`/`expenseType`/`isActive` (FIN-07) |
| POST | `/stores/{storeId}/financial-categories` | owner toko | Buat kategori finansial income/expense fixed/expense variable (FIN-07) |
| PATCH | `/stores/{storeId}/financial-categories/{categoryId}` | owner toko | Ubah nama kategori finansial tanpa mengubah klasifikasi (FIN-07) |
| POST | `/stores/{storeId}/financial-categories/{categoryId}/activate` | owner toko | Aktifkan kembali kategori non-sistem (FIN-07) |
| POST | `/stores/{storeId}/financial-categories/{categoryId}/deactivate` | owner toko | Nonaktifkan kategori non-sistem tanpa menghapus row (FIN-07) |
| GET | `/stores/{storeId}/financial-transactions` | anggota toko | Daftar transaksi finansial dengan filter + pagination (FIN-04) |
| POST | `/stores/{storeId}/financial-transactions` | anggota toko | Catat manual income atau expense variable + cash movement atomik (FIN-04) |
| GET | `/stores/{storeId}/financial-transactions/{transactionId}` | anggota toko | Detail transaksi + seluruh cash movement/reversal (FIN-04) |
| POST | `/stores/{storeId}/financial-transactions/{transactionId}/void` | owner toko | Void transaksi + reversal movement yang belum dibalik (FIN-04) |
| POST | `/stores/{storeId}/orders/{orderId}/financial-correction` | owner toko | Koreksi harga/total order + income pengganti atomik (FIN-04) |

---

## Health & kategori

### `GET /health` (public)
`200`: `{ "status": "ok" }`. Jika dependensi (DB) tidak siap: `503` `{ "status": "degraded" }`.

### `GET /store-categories` (public)
`200`: `{ "data": [{ "code": "fashion", "name": "Fashion" }, ...] }`, urut `sort_order`.
Kode: `fashion`, `elektronik`, `makanan-minuman`, `kecantikan`, `rumah-tangga`, `lainnya` (seed `0002`).

---

## Auth

Objek `Session` (response register/login):
```json
{
  "token": "<opaque>",
  "expiresAt": "2027-01-17T09:30:00Z",
  "user": { "id": "uuid", "fullName": "Mey", "email": "mey@toko.id", "username": null, "role": "owner" },
  "store": { "id": "uuid", "name": "Toko Mey", "categoryCode": "fashion", "categoryName": "Fashion" }
}
```

### `POST /auth/register` (public)
Request: `{ "fullName", "storeName", "storeCategoryCode", "email", "password" }`
- `fullName`, `storeName`: 1–120 karakter.
- `storeCategoryCode`: harus salah satu kode kategori.
- `email`: format valid, unik (case-insensitive).
- `password`: 8–128 karakter.

`201`: `Session`. Membuat toko + user `role=owner`.
`400 VALIDATION_ERROR` · `409 CONFLICT` (email sudah terdaftar).

### `POST /auth/login` (public)
Request: `{ "identifier", "password" }` — `identifier` = email atau username.
`200`: `Session`. `401 INVALID_CREDENTIALS` (pesan generik, mis. "Email/username atau kata sandi salah.").

### `POST /auth/logout` (auth)
`204` tanpa body. Token saat ini dicabut.

### `GET /auth/me` (auth)
`200`: `{ "user": {...}, "store": {...} }` (bentuk sama seperti `Session` tanpa `token`/`expiresAt`).

---

## Dashboard

### `GET /dashboard` (auth)
`200`:
```json
{
  "stats": {
    "totalProducts": 67,
    "totalStock": 670,
    "activeOrders": 67,
    "revenueToday": 670000
  },
  "todos": [
    {
      "type": "qc_failed",
      "referenceType": "product",
      "referenceId": "uuid",
      "code": "TSK-014",
      "title": "Tas Selempang Kanvas",
      "detail": "TSK-014 · Jahitan dan resleting tidak lolos"
    }
  ]
}
```

Definisi `stats`:
- `totalProducts`: jumlah `products` toko dengan `is_active = true`.
- `totalStock`: jumlah `inventory.quantity` untuk produk aktif.
- `activeOrders`: jumlah `orders` dengan status **bukan** `completed`/`cancelled` (`pending`, `waiting_qc`, `processing`, `shipped`).
- `revenueToday`: jumlah `orders.total_amount` dengan `payment_status = 'paid'` dan `paid_at` pada hari berjalan zona **Asia/Jakarta (UTC+7)**.

Definisi `todos` (maks 20, urut prioritas type seperti di bawah):
1. `qc_failed` — inspeksi terbaru per produk berstatus `failed` dan belum ada inspeksi lanjutan (`previous_inspection_id` menunjuk ke inspeksi itu). `referenceType: "product"`, `referenceId`: id produk, `code`: SKU, `title`: nama produk, `detail`: ringkasan Indonesia memuat kode + catatan/keluhan terakhir.
2. `qc_reinspection` — inspeksi terbaru per produk berstatus `pending`/`in_progress` dan memiliki `previous_inspection_id` (inspeksi ulang yang belum selesai). `referenceType: "product"`, `code`: SKU, `title`: nama produk, `detail`: memuat kode + "perlu diperiksa ulang".
3. `order_waiting_qc` — order `status = 'waiting_qc'`. `referenceType: "order"`, `referenceId`: id order, `code`: `orderNumber`, `title`: `Pesanan #<orderNumber>`, `detail`: `<jumlah item> item · menunggu pemeriksaan QC`.
4. `order_not_processed` — order `status = 'pending'`. `referenceType: "order"`, `code`: `orderNumber`, `title`: `Pesanan #<orderNumber>`, `detail`: `<jumlah item> item · belum mulai diproses`.

---

## Produk

Objek `Product`:
```json
{
  "id": "uuid",
  "sku": "TSK-014",
  "name": "Tas Selempang Kanvas",
  "description": null,
  "price": 149000,
  "isActive": true,
  "stockQuantity": 12,
  "reorderLevel": 5,
  "createdAt": "2026-12-18T09:30:00Z",
  "updatedAt": "2026-12-18T09:30:00Z"
}
```
`stockQuantity` dan `reorderLevel` berasal dari `inventory`.

Aturan: `sku` 2–40 karakter, huruf besar/angka/titik/strip/underscore (`^[A-Z0-9][A-Z0-9._-]{1,39}$`), unik per toko. `price` integer ≥ 0. `name` 1–160 karakter.

### `GET /products` (auth)
Query: `search` (cocok sebagian `sku`/`name`, case-insensitive), `isActive` (`true`|`false`), `page`, `limit`. Urut `createdAt` menurun.
`200`: list `Product`.

### `POST /products` (auth)
Request: `{ "sku", "name", "description"?, "price", "reorderLevel"? }` (`reorderLevel` default `0`).
`201`: `Product`. Membuat baris `inventory` dengan `quantity = 0`.
`400` · `409 CONFLICT` (`sku` sudah ada).

### `GET /products/{id}` (auth)
`200`: `Product`. `404` jika tidak ada/bukan milik toko.

### `PATCH /products/{id}` (auth)
Request: subset `{ "sku"?, "name"?, "description"?, "price"?, "isActive"?, "reorderLevel"? }`. Field yang tidak dikirim tidak berubah; `description: null` mengosongkan.
`200`: `Product`. `400` · `404` · `409 CONFLICT` (SKU duplikat).
Tidak ada `DELETE` di v1; nonaktifkan lewat `isActive: false` (riwayat tetap utuh).

---

## Inventori

Objek `InventoryItem`: `{ "productId", "sku", "name", "quantity", "reorderLevel", "isLow", "isActive", "updatedAt" }` — `isLow = quantity <= reorderLevel`.

### `GET /inventory` (auth)
Query: `lowStock` (`true` → hanya `quantity <= reorder_level`), `isActive` (opsional, filter produk aktif/nonaktif), `page`, `limit`. Semua produk toko ditampilkan kecuali difilter. Urut `quantity` menaik lalu `sku`.
`200`: list `InventoryItem`.

### `POST /inventory/{productId}/movements` (auth)
Request: `{ "delta": -3, "reason": "outbound", "note"? }`
- `delta`: integer ≠ 0. `reason`: `inbound` | `outbound` | `return` | `adjustment` | `other` (`sale` hanya dibuat otomatis oleh order).
- Stok baru = `quantity + delta`; jika < 0 → `409 INSUFFICIENT_STOCK`.
- Nilai `quantity >= 0` tidak boleh dilampaui (stok tidak boleh negatif).

`201`:
```json
{
  "movement": {
    "id": "uuid", "productId": "uuid", "delta": -3, "reason": "outbound",
    "referenceType": null, "referenceId": null, "note": "Barang rusak", "createdAt": "..."
  },
  "quantity": 9
}
```
`400` · `404` · `409 INSUFFICIENT_STOCK`.

### `GET /inventory/{productId}/movements` (auth)
Query: `page`, `limit`. Urut `createdAt` menurun.
`200`: list movement (bentuk sama seperti `movement` di atas) + `meta`.

---

## Pesanan

Status order: `pending` → `waiting_qc` → `processing` → `shipped` → `completed`; `cancelled` dapat dari `pending`/`waiting_qc`/`processing`. Status `completed`/`cancelled` final.
Status pembayaran: `unpaid` → `paid` → `refunded` (`refunded` final).

Objek `Order`:
```json
{
  "id": "uuid",
  "orderNumber": "INV-2067",
  "customerName": "Budi",
  "customerPhone": "08123456789",
  "customerAddress": "Jl. Contoh 1",
  "status": "pending",
  "paymentStatus": "unpaid",
  "totalAmount": 298000,
  "notes": null,
  "paymentAccountId": "uuid-akun",
  "paymentAccount": { "id": "uuid-akun", "name": "Rekening Operasional", "accountType": "bank" },
  "paidAt": null,
  "items": [
    { "id": "uuid", "productId": "uuid", "sku": "TSK-014", "name": "Tas Selempang Kanvas",
      "quantity": 2, "unitPrice": 149000, "lineTotal": 298000 }
  ],
  "createdAt": "...", "updatedAt": "..."
}
```

### Runtime aktif Axum (AXUM-10)

Empat route pesanan aktif di router Axum memakai `AuthenticatedUser` (JWT Bearer) dan nested `storeId` di path:

- `GET /api/v1/stores/{storeId}/orders`
- `POST /api/v1/stores/{storeId}/orders`
- `GET /api/v1/stores/{storeId}/orders/{orderId}`
- `PATCH /api/v1/stores/{storeId}/orders/{orderId}`

`storeId` dan `orderId` hanya diambil dari path URL. Tenant dan role toko **tidak** diambil dari body, query, JWT, maupun frontend; role selalu dibaca ulang dari `store_members` di database tanpa cache. Body request memakai `deny_unknown_fields`: field asing (mis. `storeId`, `role`) ditolak `400 VALIDATION_ERROR`. Query string hanya membaca parameter yang didokumentasikan; parameter lain seperti `?storeId=...` diabaikan dan tidak mengganti tenant.

**Matriks permission order**

| Operasi | Method & path | `owner` | `staff` | Bukan anggota |
| --- | --- | --- | --- | --- |
| Daftar pesanan (`ListOrders`) | `GET /stores/{storeId}/orders` | ✔ | ✔ | `404 NOT_FOUND` |
| Buat pesanan (`CreateOrder`) | `POST /stores/{storeId}/orders` | ✔ | `403 FORBIDDEN` | `404 NOT_FOUND` |
| Detail pesanan (`ViewOrder`) | `GET /stores/{storeId}/orders/{orderId}` | ✔ | ✔ | `404 NOT_FOUND` |
| Ubah pesanan (`UpdateOrder`) | `PATCH /stores/{storeId}/orders/{orderId}` | ✔ | `403 FORBIDDEN` | `404 NOT_FOUND` |

`POST`/`PATCH` order dibatasi untuk `owner` karena dapat mengubah stok dan mencatat efek finansial. Pemanggil non-member terhadap `storeId` target selalu menerima `404 NOT_FOUND` (toko ada maupun tidak; anti-enumerasi). Anggota dengan role tanpa permission menerima `403 FORBIDDEN`. Pesanan yang tidak ada atau milik toko lain juga `404 NOT_FOUND`.

**Isolasi tenant dan mitigasi TOCTOU**

- Setiap query daftar/detail/update pesanan dibatasi `store_id` target di SQL; order milik toko lain tidak pernah diambil berdasarkan `orderId` saja lalu diperiksa tenant setelahnya.
- Setiap operasi order (termasuk list, detail, dan transisi non-completion) membuka transaksi PostgreSQL dan memverifikasi otorisasi di dalam transaksi yang sama sebelum query/mutasi: lock `users` (`FOR SHARE`) → `store_members` (`FOR UPDATE`) → query/mutasi order. Role diperiksa terhadap matriks di atas di dalam transaksi.
- Konsekuensi konkurensi: pencabutan membership, demosi role, atau deaktivasi akun yang commit lebih dulu membuat operasi order ditolak (`404 NOT_FOUND` untuk non-member, `403 FORBIDDEN` untuk role tidak berizin, `401 UNAUTHENTICATED` untuk akun nonaktif) tanpa mutasi. Jika operasi order memperoleh lock lebih dulu, operasi selesai dan commit sebelum perubahan membership/role berlaku.
- Efek stok dan finansial order berada dalam transaksi yang sama dengan perubahan order; kegagalan salah satu langkah me-rollback seluruh perubahan.

### `GET /stores/{storeId}/orders` (JWT + anggota toko `owner`/`staff`)
Query: `status`, `paymentStatus`, `search` (cocok `orderNumber`/`customerName`), `page`, `limit`. Urut `createdAt` menurun. Item list memuat ringkasan order tanpa `items` (sertakan `itemCount` = total `quantity`).
`200`: `{ "data": [...], "meta": { "page", "limit", "total" } }`.
Error: `400 VALIDATION_ERROR` (`storeId`/query tidak valid) · `401 UNAUTHENTICATED` (tanpa/token invalid/akun nonaktif) · `404 NOT_FOUND` (bukan anggota toko atau toko tidak ada).

### `POST /stores/{storeId}/orders` (JWT + `owner` toko)
Request: `{ "customerName", "customerPhone"?, "customerAddress"?, "notes"?, "paymentAccountId", "items": [{ "productId", "quantity", "unitPrice"? }] }`
- `customerName` wajib, trim 1–120 karakter; `customerPhone` opsional 5–30 karakter; `customerAddress` opsional maks. 500 karakter; `notes` opsional maks. 1000 karakter. Field asing ditolak `400 VALIDATION_ERROR`.
- `paymentAccountId` wajib (UUID `financial_accounts.id`). Akun harus ada, aktif, dan milik toko yang sama; akun tidak ada/lintas toko → `404 NOT_FOUND`, akun nonaktif → `409 CONFLICT`, UUID tidak valid/tidak dikirim/null → `400 VALIDATION_ERROR`. Validasi berjalan dalam transaksi yang sama dengan create order; kegagalan tidak menyisakan order/item parsial.
- `items`: 1–100 baris; `quantity` integer ≥ 1; `productId` harus produk toko (`isActive = true`, jika tidak → `400 VALIDATION_ERROR`/`404 NOT_FOUND` untuk produk toko lain).
- `unitPrice` default = `products.price` saat ini; jika dikirim harus integer ≥ 0.
- `totalAmount` dihitung server = jumlah `lineTotal`.
- `orderNumber` dibuat server, format `INV-<angka>` (unik per toko). Status awal selalu `pending`, pembayaran `unpaid` (pemilihan akun tidak menandai order sudah dibayar). Tidak mengubah stok.

`201`: `Order` (memuat `paymentAccountId` dan `paymentAccount { id, name, accountType }`). Error: `400 VALIDATION_ERROR` · `401 UNAUTHENTICATED` · `403 FORBIDDEN` (staff) · `404 NOT_FOUND` (bukan anggota, toko/produk tidak ada, produk atau akun toko lain) · `409 CONFLICT` (mis. akun nonaktif atau `orderNumber`/SKU bentrok).

### `GET /stores/{storeId}/orders/{orderId}` (JWT + anggota toko `owner`/`staff`)
`200`: `Order`. Error: `400 VALIDATION_ERROR` (UUID path tidak valid) · `401 UNAUTHENTICATED` · `404 NOT_FOUND` (bukan anggota, toko tidak ada, atau pesanan tidak ada/milik toko lain).

### `PATCH /stores/{storeId}/orders/{orderId}` (JWT + `owner` toko)
Request: subset `{ "status"?, "paymentStatus"?, "notes"?, "paymentAccountId"? }`. Field asing ditolak `400 VALIDATION_ERROR`; `status`/`paymentStatus`/`paymentAccountId` bernilai `null` atau di luar enum/format ditolak `400`; `notes: null` menghapus catatan.
- `paymentAccountId` (FIN-06): hanya `owner`, hanya boleh diubah selama `paymentStatus = unpaid` dan order belum memiliki `financial_cash_movements`. Akun harus aktif dan milik toko yang sama (tidak ada/lintas toko → `404 NOT_FOUND`, nonaktif → `409 CONFLICT`). Perubahan akun setelah order `paid` atau sudah ada cash movement ditolak `409 CONFLICT`. Bila request mengubah akun dan `paymentStatus: paid` sekaligus, update order + validasi akun berjalan atomik di bawah lock order; akun baru yang tersimpan dipakai untuk inflow. `null` tidak dapat dipakai menghapus pilihan akun.
- `status` hanya transisi yang diizinkan di atas; selain itu `409 INVALID_TRANSITION`.
- `paymentStatus`: `unpaid` → `paid` (server set `paidAt = now`), `paid` → `refunded` (`paidAt` dipertahankan); selain itu `409 INVALID_TRANSITION`.
- **Efek stok**: saat transisi status ke `shipped`, server membuat `stock_movements` `reason = 'sale'`, `delta = -quantity` per item (`reference_type = 'order'`, `reference_id = order.id`, `created_by` = user). Trigger `stock_movements_integrity` (migration `0010_stock_movement_actor_store_members.sql`) memvalidasi `created_by` melalui `store_members` toko produk (dengan fallback kompatibilitas untuk data legacy yang masih memakai `users.store_id`; runtime Axum tidak membaca kolom legacy itu). Jika stok salah satu item kurang → `409 INSUFFICIENT_STOCK` dan **seluruh perubahan dibatalkan** (transaksi DB, status tidak berubah).
- **Efek finansial (FIN-02)**: seluruh efek berada dalam transaksi yang sama dengan perubahan order (gagal salah satu → rollback total).
  - Saat transisi status menjadi `completed`, server mencatat satu `financial_transactions` `transaction_type = 'income'`, `source_type = 'order_completion'`, `order_id = order.id`, `amount = order.totalAmount` tersimpan, `status = 'posted'`, `occurred_at` = waktu transisi, memakai kategori income default aktif milik toko. Order dengan `totalAmount = 0` ditolak `409 INVALID_TRANSITION` dan seluruh PATCH rollback.
  - Cash inflow hanya untuk pembayaran aktual (`direction = 'inflow'`) pada akun pembayaran order (`orders.payment_account_id`), sebesar nilai pendapatan order dan `occurred_at = order.paidAt`. Untuk row historis tanpa `payment_account_id`, FIN-02 memakai fallback akun default aktif toko (lihat Catatan FIN-06):
    - order sudah `paid` sebelum completion atau menjadi `paid` pada PATCH completion yang sama → income transaction + cash movement dibuat bersama saat completion;
    - completion saat order masih `unpaid` → hanya income transaction;
    - order yang sudah `completed` lalu `unpaid` → `paid` → hanya cash movement (tanpa income transaction kedua).
  - Aktor pencatat harus pengguna aktif yang terdaftar di `store_members` toko tersebut. Pada route Axum, non-member sudah ditolak `404 NOT_FOUND` oleh authorization layer sebelum domain dipanggil, staff ditolak `403 FORBIDDEN`, dan akun nonaktif `401 UNAUTHENTICATED`; seluruh PATCH rollback. Kategori income default atau akun pembayaran yang tidak ada/tidak aktif → `409 CONFLICT` dan rollback. Idempotency dijaga constraint database: maksimal satu transaksi `order_completion` berstatus `posted` per order (sejak migration `0012`; baris historis berstatus `void` tetap tersimpan) dan maksimal satu cash movement inflow untuk key `order:<orderId>:completion:inflow`; transisi berulang/bersamaan ditolak `409 INVALID_TRANSITION` atau `409 CONFLICT`. Koreksi harga lewat FIN-04 memakai baris void + income pengganti dengan key inflow berbeda sehingga tetap maksimal satu income posted per order.
  - Refund (`paid` → `refunded`) belum memiliki accounting reversal: perilaku transisi pembayaran tidak berubah dan baris finansial yang sudah tercatat tidak diubah/dihapus (keputusan refund accounting masih terbuka).
- `notes` boleh diubah kapan saja.
`200`: `Order`. Error: `400 VALIDATION_ERROR` · `401 UNAUTHENTICATED` · `403 FORBIDDEN` (staff) · `404 NOT_FOUND` (bukan anggota, toko/pesanan tidak ada, pesanan toko lain) · `409 INVALID_TRANSITION` · `409 INSUFFICIENT_STOCK` · `409 CONFLICT`.

### Legacy server sinkron (bukan runtime aktif)
Route `/api/v1/orders*` (tanpa nested `storeId`) hanya ada di server sinkron legacy yang dipertahankan untuk test; binary utama tidak menjalankannya. Kontrak legacy memakai token sesi opaque terikat `store_id` dan semantik order/stok/finansial yang sama; client baru wajib memakai route Axum `/api/v1/stores/{storeId}/orders*` di atas.

---

## Catatan FIN-06 — Pemilihan Akun Pembayaran Order

FIN-06 menambahkan pilihan akun pembayaran pada order melalui migration `0013_order_payment_account_selection.sql`: kolom nullable `orders.payment_account_id uuid`, composite FK tenant-scoped `(payment_account_id, store_id)` → `financial_accounts (id, store_id)` dengan `ON DELETE RESTRICT`, dan index `(store_id, payment_account_id)`. Tidak ada kolom metode pembayaran terpisah; label UI (`COD`/`Transfer Bank`/`QRIS`) dipetakan UI ke akun `cash`/`bank`/`ewallet`.

- **Create/update**: `paymentAccountId` wajib saat create, opsional saat update; validasi akun aktif + milik toko dilakukan di transaksi yang sama dengan otorisasi dan mutasi order. Order tetap dibuat `pending`/`unpaid`.
- **Response**: list/detail/create/update memuat `paymentAccountId` dan `paymentAccount { id, name, accountType }`. Untuk row historis tanpa akun keduanya `null`.
- **Perubahan akun**: hanya owner, hanya selama `paymentStatus = unpaid` dan belum ada cash movement order; pergantian setelah paid/movement atau ke akun nonaktif → `409 CONFLICT`; akun lintas toko/tidak ada → `404 NOT_FOUND`.
- **Revenue vs cash**: jumlah, kategori, `source_type`, dan total revenue order tidak berubah. Pemilihan akun hanya menentukan `financial_cash_movements.account_id`; semua inflow order (baik completion saat sudah paid maupun pembayaran setelah completed) memakai akun tersimpan pada order. Urutan/lifecycle FIN-02 tidak berubah (tidak ada inflow prematur saat order belum completed).
- **Order historis/backfill**: migration `0013` mengisi `payment_account_id` order lama hanya bila toko memiliki akun default aktif (`is_default = true AND is_active = true`). Order lama pada toko tanpa akun default aktif dibiarkan `NULL`; saat inflow dibuat, backend memakai fallback akun default aktif FIN-02. Toko baru lewat `POST /api/v1/stores` selalu memiliki akun default `Kas`, sehingga order barunya tidak pernah tanpa akun.
- **Konkurensi**: update akun memakai lock order `FOR UPDATE` yang sama dengan transisi pembayaran/completion; penggantian akun dan pembayaran bersamaan diserialkan. Bila pembayaran lebih dulu, penggantian ditolak `409 CONFLICT`; bila penggantian lebih dulu, inflow memakai akun baru yang tersimpan. Unique idempotency FIN-02 tetap mencegah inflow ganda.

---

## Catatan FIN-02 — Pencatatan Pendapatan Order

Implementasi backend mengikuti aturan di atas tanpa endpoint baru di luar route order/store. Konfigurasi default finansial per toko berasal dari migration `0009_financial_order_income_defaults.sql`: kolom `is_default` + unique partial index per toko/tipe (kategori) dan per toko (akun), backfill kategori sistem `Penjualan` (income) dan akun `Kas` (cash) untuk toko yang sudah ada, serta `financial_cash_movements.idempotency_key` unik untuk inflow order (`order:<orderId>:completion:inflow`). Sejak FIN-08, migration `0014_default_fixed_expense_category_other.sql` menambahkan kategori sistem fixed expense `Other` (`expense`/`fixed`, system/active/non-default) untuk setiap toko existing beserta unique partial index anti-duplikasi sistem `Other` per toko. Toko baru yang dibuat lewat runtime Axum harus melalui `POST /api/v1/stores`; handler memanggil `domain::finance::provision_store_defaults` di dalam transaksi yang sama dengan pembuatan toko dan membership `owner`, sehingga toko baru langsung memiliki kategori `Penjualan`, kategori `Other`, dan akun `Kas` default. Registrasi publik (`POST /api/v1/auth/register`) tidak membuat toko/default secara implisit. Toko yang dibuat lewat jalur legacy di luar `POST /api/v1/stores` tidak otomatis mendapat default dan completion akan ditolak `409 CONFLICT` sampai default diprovisi.

---

## SOP QC

Objek `QcSop` (detail):
```json
{
  "id": "uuid",
  "productId": null,
  "title": "QC Tas Kanvas",
  "description": "Pemeriksaan sebelum dikirim",
  "isActive": true,
  "items": [
    { "id": "uuid", "position": 1, "instruction": "Periksa jahitan" },
    { "id": "uuid", "position": 2, "instruction": "Periksa resleting" }
  ],
  "createdAt": "...", "updatedAt": "..."
}
```

### `GET /qc-sops` (auth)
Query: `productId` (termasuk SOP umum? filter hanya jika dikirim), `isActive`, `page`, `limit`. Urut `createdAt` menurun.
`200`: list ringkasan `{ id, productId, title, description, isActive, itemCount, createdAt, updatedAt }`.

### `POST /qc-sops` (auth)
Request: `{ "title", "productId"?, "description"?, "items": [{ "instruction" }] }`
- `items` 1–50; `instruction` 1–500 karakter; `position` = urutan array mulai 1.
- `productId` opsional; jika diisi harus produk toko (`404` jika tidak).
`201`: `QcSop` detail.

### `GET /qc-sops/{id}` (auth)
`200`: `QcSop` detail. `404`.

### `PATCH /qc-sops/{id}` (auth)
Request: subset `{ "title"?, "productId"?, "description"?, "isActive"?, "items"? }`.
- Jika `items` dikirim, **mengganti seluruh** item (1–50; posisi diurutkan ulang dari 1). Item inspeksi lama tidak berubah (snapshot).
- `productId: null` membuat SOP umum.
`200`: `QcSop` detail. `400` · `404`.

---

## Inspeksi QC

Status inspeksi: `pending`, `in_progress`, `passed`, `failed`. `passed`/`failed` final.

Objek `QcInspection` (detail):
```json
{
  "id": "uuid",
  "productId": "uuid",
  "product": { "id": "uuid", "sku": "KPO-203", "name": "Kaos Polos Oversize Hitam" },
  "sopId": "uuid",
  "sop": { "id": "uuid", "title": "QC Kaos" },
  "orderId": null,
  "orderNumber": null,
  "orderItemId": null,
  "previousInspectionId": null,
  "status": "pending",
  "notes": null,
  "inspectedBy": null,
  "checks": [
    { "id": "uuid", "position": 1, "instruction": "Periksa jahitan", "passed": null, "note": null, "checkedAt": null }
  ],
  "startedAt": null,
  "completedAt": null,
  "createdAt": "...", "updatedAt": "..."
}
```

### `GET /qc-inspections` (auth)
Query: `status`, `productId`, `orderId`, `page`, `limit`. Urut `createdAt` menurun.
`200`: list ringkasan `{ id, productId, productSku, productName, sopId, sopTitle, orderId, orderNumber, previousInspectionId, status, createdAt, completedAt }`.

### `POST /qc-inspections` (auth)
Request: `{ "productId", "sopId", "orderId"?, "orderItemId"? }`
- `productId`, `sopId` harus milik toko; `sop.product_id` boleh null (umum) atau sama dengan `productId` (jika tidak cocok → `400 VALIDATION_ERROR`).
- Jika `orderId` diisi: order milik toko dan `orderItemId` (jika ada) milik order tersebut.
- Server menyalin seluruh `qc_sop_items` ke `qc_inspection_checks` (snapshot `position`, `instruction`, `sop_item_id`), `passed = null`. Status `pending`.

`201`: `QcInspection` detail. `400` · `404`.

### `GET /qc-inspections/{id}` (auth)
`200`: `QcInspection` detail. `404`.

### `PATCH /qc-inspections/{id}` (auth)
Request: `{ "checks"?: [{ "id": "check-uuid", "passed": true, "note"?: "..." }], "notes"?: "..." }`
- Hanya boleh saat status `pending` atau `in_progress`; jika sudah final → `409 INVALID_TRANSITION`.
- `checks`: setiap `id` harus milik inspeksi ini; `passed` boolean. Server mengisi `checked_at = now` saat `passed` tidak null. Semua check bersifat "full replace nilai yang dikirim" (yang tidak dikirim tidak berubah).
- Hitung status setelah update:
  - semua check `passed` tidak null dan semuanya `true` → `passed` (`completedAt = now`, `inspectedBy` = user).
  - semua check `passed` tidak null dan ada `false` → `failed` (`completedAt = now`, `inspectedBy` = user).
  - ada check terisi tapi belum semua → `in_progress` (`startedAt` = now jika masih null); `completedAt` tetap null.
  - tidak ada check terisi → `pending`.

`200`: `QcInspection` detail. `400` · `404` · `409 INVALID_TRANSITION`.

### `POST /qc-inspections/{id}/reinspect` (auth)
- Hanya untuk inspeksi berstatus `failed` dan belum memiliki inspeksi lanjutan (`previous_inspection_id = id`) → jika tidak, `409 INVALID_TRANSITION` / `409 CONFLICT`.
- Membuat inspeksi baru `pending` dengan `previous_inspection_id = id`, `productId`/`sopId`/`orderId`/`orderItemId` sama, dan salinan `checks` (posisi, instruksi, `sop_item_id`, semua `passed = null`).

`201`: `QcInspection` detail (baru).

---

## Endpoint AuthN & User Management (AXUM-06 — PostgreSQL)

Status: **aktif dan persisten di PostgreSQL**. Endpoint ini terdaftar di router Axum (`GET /health` + `/api/v1/auth/*` + `/api/v1/users/*` + `/api/v1/stores` + `/api/v1/stores/{storeId}` + nested `/api/v1/stores/{storeId}/orders*` + nested `/api/v1/stores/{storeId}/fixed-expense-*`) dan memakai `SqlxPool` bersama yang dibuat sekali saat startup (`AppState::from_config`) dengan `PostgresUserRepository`, `PostgresStoreMembershipRepository`, dan `PostgresStoreRepository`. Pool memakai TLS wajib `VerifyFull` (AXUM-05); kegagalan koneksi/TLS membuat startup gagal, tanpa fallback in-memory pada jalur production. Skema pengguna berasal dari `0004_users_auth_and_store_members.sql` (kolom `users.timezone` ditambahkan migration `0011_fixed_expense_templates_reminders.sql`); refresh session dari `0005_refresh_sessions.sql` (aman diterapkan pada Supabase yang sudah memiliki tabel `refresh_sessions`). Implementasi store-scoped lama (`register` dengan `storeName`/`storeCategoryCode`, token opaque + sesi DB) tetap dipertahankan di server sinkron legacy untuk test. Pada binary utama (`axum::serve`), path `/api/v1/auth/*` mengikuti kontrak bagian ini.

Pemisahan role:
- **Platform-level role** (`platformRole`): hanya `user` atau `admin`. Registrasi publik selalu `user`; client tidak dapat mengirim role lewat body.
- **Store-level role**: `owner`/`staff` adalah nilai `store_members.role` (tabel tersedia sejak AXUM-04, dipakai endpoint toko sejak AXUM-07). Nilai `owner`/`staff` **bukan** platform role dan ditolak (HTTP 400) pada endpoint Axum.
- Kolom/model legacy `users.role` dan `users.store_id` tidak dipakai sebagai sumber otorisasi platform maupun keanggotaan toko. `users.store_id` dipertahankan nullable untuk kompatibilitas legacy; otoritas keanggotaan toko hanya ada di `store_members`.

Konvensi tambahan:
- Token akses berupa **JWT HS256** (`accessToken`), dikirim `Authorization: Bearer <jwt>`. Klaim wajib untuk token Axum: `sub` (ID user), `role` (platform role `user`/`admin`), `iat`, `exp`; ditambah `iss` dan `jti`; akun tanpa toko tidak memuat `store_id`. Masa berlaku default **15 menit** (900 detik) dan dapat dikonfigurasi lewat `JWT_TTL_MINUTES` (1–1440); `expiresIn` = detik sesuai TTL. Signature dan expiration selalu divalidasi; token invalid/kedaluwarsa → `401`.
- Extractor `AuthenticatedUser` memvalidasi format Bearer, signature, expiration, klaim `role`, keberadaan user di PostgreSQL, status aktif, dan kecocokan role klaim dengan `platformRole` tersimpan. Missing/invalid/expired/legacy token tanpa `role` → `401 UNAUTHENTICATED`; role tidak mencukupi → `403 FORBIDDEN`.
- Refresh token opaque acak 32 byte (64 karakter hex) hanya dikirim lewat cookie `scm_refresh` (`HttpOnly; Path=/api/v1/auth; SameSite=Lax; Max-Age=<TTL refresh>; Secure` bila `COOKIE_SECURE=true`); database hanya menyimpan hash SHA-256-nya di `refresh_sessions.token_hash`. Refresh token tidak pernah muncul di body JSON.
- Email disimpan/dicocokkan dalam huruf kecil. Password 8–128 karakter, disimpan sebagai hash Argon2id dan tidak pernah dikembalikan.
- **Timezone pengguna**: `users.timezone` (IANA, default `Asia/Jakarta` untuk akun lama/registrasi tanpa field) dipakai untuk tanggal kalender lokal operasi FIN-03A. Nilai divalidasi terhadap `pg_timezone_names` PostgreSQL; nama tidak valid → `400 VALIDATION_ERROR` dengan field `timezone`. Sumber ini hanya berasal dari profil pengguna terautentikasi (bukan IP/header/server timezone).
- Rate limit per IP untuk `register`/`login`/`refresh` → `429 RATE_LIMITED` + header `Retry-After`.
- DTO memakai `deny_unknown_fields`: field asing (mis. `role`/`platformRole` saat registrasi, `passwordHash` saat PATCH) → `400 VALIDATION_ERROR`.

| Method | Path | Auth | Ringkasan |
| --- | --- | --- | --- |
| POST | `/auth/register` | – | Registrasi publik; `platformRole` selalu `user` |
| POST | `/auth/login` | – | Login email+password; menerbitkan JWT + refresh cookie |
| POST | `/auth/refresh` | cookie refresh | Rotasi refresh token; menerbitkan JWT + cookie baru |
| GET | `/auth/me` | ✔ | Profil user dari JWT dan PostgreSQL |
| POST | `/auth/logout` | ✔ | Cabut refresh session + hapus cookie `scm_refresh` (`204`) |
| POST | `/users` | admin | Buat akun (`platformRole` `user`/`admin`) |
| GET | `/users` | admin | Daftar user (`page`, `limit`, `search`) |
| GET | `/users/{id}` | admin | Detail user |
| PATCH | `/users/{id}` | admin | Ubah `fullName`/`email`/`platformRole` |
| DELETE | `/users/{id}` | admin | Nonaktifkan akun (soft delete) |

DTO `User`: `{ "id": "uuid", "fullName": "...", "email": "...", "platformRole": "user" | "admin", "isActive": true, "timezone": "Asia/Jakarta", "createdAt": "...", "updatedAt": "..." }` (tanpa password/hash). Field `createdAt`/`updatedAt` berformat RFC3339 UTC.

### `POST /auth/register` (publik)
Request: `{ "fullName", "email", "password", "timezone"?: "<IANA>" }` (`name` diterima sebagai alias transisi; `timezone` opsional default `Asia/Jakarta`). Field privilege (`role`, `platformRole`, `isAdmin`, dll.) ditolak `400`. Timezone tidak valid/tidak dikenal PostgreSQL → `400 VALIDATION_ERROR` field `timezone`.
`201`: `{ "message": "Registrasi berhasil.", "user": User }`. Akun aktif dengan `platformRole = "user"`.
`400` validasi · `409 CONFLICT` email sudah terdaftar · `429` rate limit.

### `POST /auth/login` (publik)
Request: `{ "email", "password" }`.
`200`: `{ "accessToken": "<jwt>", "tokenType": "Bearer", "expiresIn": 900, "user": User }` (`expiresIn` = detik sesuai TTL; default 900 = 15 menit). Header `Set-Cookie: scm_refresh=<token>; HttpOnly; Path=/api/v1/auth; SameSite=Lax; Max-Age=<TTL refresh>; Secure` (bila `COOKIE_SECURE=true`). Refresh session baru dibuat di PostgreSQL; refresh token tidak dikembalikan di JSON.
`400` validasi · `401 INVALID_CREDENTIALS` (generik untuk email tidak ada, password salah, atau akun nonaktif) · `429` rate limit.

### `POST /auth/refresh` (cookie `scm_refresh`)
Tidak memerlukan body; token dibaca dari cookie `scm_refresh`. Server melakukan hash SHA-256, mencari session aktif di PostgreSQL dalam satu transaksi, memvalidasi expiration/revocation/status akun, mencabut session lama, membuat refresh token baru (hash baru), dan menerbitkan JWT baru. Rotasi bersifat atomic; refresh token lama tidak dapat digunakan kembali.
`200`: `{ "accessToken": "<jwt baru>", "tokenType": "Bearer", "expiresIn": 900, "user": User }` + `Set-Cookie: scm_refresh=<token baru>; ...`.
`401 UNAUTHENTICATED` bila cookie tidak ada, token tidak dikenal, kedaluwarsa, sudah dicabut, atau akun nonaktif · `429` rate limit.

### `GET /auth/me` (auth)
`200`: `{ "user": User }`. Tanpa/token tidak valid/kedaluwarsa/role invalid/user nonaktif → `401 UNAUTHENTICATED`.

### `POST /auth/logout` (auth)
Memerlukan Bearer JWT valid; tanpa JWT valid → `401`. Bila cookie `scm_refresh` ada, refresh session terkait milik pengguna dicabut di PostgreSQL. `204` tanpa body + `Set-Cookie: scm_refresh=; HttpOnly; Path=/api/v1/auth; SameSite=Lax; Max-Age=0` (+ `Secure` bila dikonfigurasi). Akun dan data bisnis tidak dihapus; refresh token lama tidak dapat digunakan lagi. Access token JWT yang sudah diterbitkan tetap valid secara stateless sampai expiration (keputusan MVP; tidak ada denylist/versioning).

### `POST /users` (admin)
Request: `{ "fullName", "email", "password", "platformRole"?: "user" | "admin", "timezone"?: "<IANA>" }` (default `platformRole` `user`, default `timezone` `Asia/Jakarta`; alias transisi `name`/`role` diterima; `owner`/`staff` ditolak `400`).
`201`: `{ "user": User }`. `400` validasi (termasuk timezone tidak valid) · `401` · `403` bukan admin · `409` email duplikat.

### `GET /users` (admin)
Query: `page` (default 1), `limit` (default 20, 1–100), `search` (nama/email, case-insensitive, maks 100 karakter).
`200`: `{ "items": [User], "page": 1, "limit": 20, "total": 0 }`. `400` · `401` · `403`.

### `GET /users/{id}` (admin)
`200`: `{ "user": User }`. `400` UUID tidak valid · `401` · `403` · `404`.

### `PATCH /users/{id}` (admin)
Request: kombinasi `fullName`, `email`, `platformRole`, `timezone` (alias `name`/`role`); minimal satu field. Password/hash, nilai `owner`/`staff`, dan timezone tidak valid/tidak dikenal ditolak (`400`).
`200`: `{ "user": User }`. `400` · `401` · `403` · `404` · `409` email duplikat.

### `DELETE /users/{id}` (admin)
Menonaktifkan akun (`isActive = false`), data tidak dihapus. `204`. `400` · `401` · `403` · `404`. Akun nonaktif tidak dapat login dan tokennya ditolak.

### Known issues (AXUM-06/07)
- Belum ada provisioning admin awal untuk produksi; admin di-seed lewat SQL/repository test/lokal.
- Endpoint legacy `/auth/register` dan `/auth/login` (store-scoped) tetap memakai kontrak lama di server sinkron.
- Logout tidak mencabut access token JWT yang masih berlaku sampai expiration (stateless MVP); refresh session dicabut dan cookie dihapus.
- Frontend masih mock/read-only dan belum memanggil API ini; penghapusan access token di sisi frontend saat logout menjadi tanggung jawab pemilik frontend.
- Endpoint pembuatan toko eksplisit `POST /api/v1/stores` tersedia sejak AXUM-10; undangan staf dan manajemen anggota toko (ubah/hapus role) belum ada sehingga keanggotaan selain owner toko baru masih diisi lewat SQL/repository/admin terpisah.
- Access token JWT tidak memuat role toko; role toko selalu dibaca ulang dari `store_members` pada setiap request (perubahan/penghapusan membership langsung berlaku).

---

## Otorisasi Tingkat Toko (AXUM-07 — PostgreSQL)

Fondasi otorisasi toko membaca keanggotaan dari tabel `store_members` (SQLx, query parameterized) berdasarkan `(user_id, store_id)` dan role toko (`owner`/`staff`). Pemeriksaan dilakukan di backend pada setiap request: `AuthenticatedUser` memvalidasi JWT dan akun platform terlebih dahulu, lalu authorization layer memeriksa keanggotaan/role toko. Tidak ada pembacaan `users.role`/`users.store_id` legacy untuk keputusan ini. `platformRole = "admin"` **tidak** otomatis menjadi `owner`/`staff` toko mana pun; admin tetap harus punya baris `store_members` yang sah.

Aturan role toko per operasi (AXUM-09/AXUM-10/FIN-03A/FIN-04/FIN-05/FIN-07):
- `owner`: membaca detail toko, mengubah data toko (`PATCH /stores/{storeId}`), seluruh operasi pesanan (list, create, detail, update), seluruh operasi pengeluaran tetap FIN-03A, membuat akun finansial FIN-05, membuat/mengubah/mengaktifkan/menonaktifkan kategori finansial FIN-07, serta void transaksi dan koreksi order FIN-04.
- `staff`: membaca detail toko dan pesanan toko (`GET` list/detail pesanan); tidak boleh membuat/mengubah pesanan maupun data toko. Untuk FIN-03A, `staff` **boleh** melakukan seluruh operasi template dan reminder (lihat bagian Pengeluaran Tetap). Untuk FIN-04, `staff` boleh membaca daftar/detail transaksi dan mencatat manual income/expense variable, tetapi tidak boleh void/reversal atau mengoreksi order. Untuk FIN-05, `staff` boleh membaca daftar akun finansial toko tetapi tidak boleh membuat akun. Untuk FIN-07, `staff` boleh membaca daftar kategori finansial tetapi tidak boleh membuat, mengubah nama, atau mengubah status aktifnya.
- `POST /stores`: tidak membutuhkan role toko yang sudah ada; setiap user aktif terautentikasi dapat membuat toko baru dan otomatis menjadi `owner` toko tersebut.
- Matriks ringkas: `ViewStore` = `owner`+`staff`; `ManageStore` = `owner`; `ListOrders` = `owner`+`staff`; `CreateOrder` = `owner`; `ViewOrder` = `owner`+`staff`; `UpdateOrder` = `owner`; `ViewFixedExpenseTemplates`/`ManageFixedExpenseTemplates`/`ViewFixedExpenseReminders`/`ConfirmFixedExpenseReminder` = `owner`+`staff`; `ViewFinancialAccounts` = `owner`+`staff`; `CreateFinancialAccount` = `owner`; `ViewFinancialCategories` = `owner`+`staff`; `ManageFinancialCategories` = `owner`; `ViewFinancialTransactions`/`RecordManualFinancialTransaction` = `owner`+`staff`; `VoidFinancialTransaction`/`CorrectOrderFinancials` = `owner`.
- Bukan anggota `store_members` untuk toko tersebut → `404 NOT_FOUND` (baik toko ada maupun tidak; mencegah enumerasi toko). Anggota yang role-nya tidak memiliki permission operasi (mis. `staff` pada `PATCH` toko atau create/update pesanan) → `403 FORBIDDEN`.
- `storeId` hanya diambil dari path URL. Body request memakai `deny_unknown_fields` sehingga field seperti `storeId`/`role` ditolak `400 VALIDATION_ERROR`; query string seperti `?storeId=...` tidak dipakai untuk identitas/otorisasi. Pembuatan toko lewat `POST /stores` selalu membuat role `owner` untuk pemanggil; role tidak dapat dikirim di body.

| Method | Path | Auth | Ringkasan |
| --- | --- | --- | --- |
| POST | `/stores` | JWT (user aktif) | Buat toko + membership `owner` + default finansial secara atomik (AXUM-10) |
| GET | `/stores/{storeId}` | JWT + anggota toko (`owner`/`staff`) | Detail toko + role keanggotaan pemanggil |
| PATCH | `/stores/{storeId}` | JWT + `owner` toko | Ubah nama toko |
| GET | `/stores/{storeId}/orders` | JWT + anggota toko (`owner`/`staff`) | Daftar pesanan toko (AXUM-10) |
| POST | `/stores/{storeId}/orders` | JWT + `owner` toko | Buat pesanan (AXUM-10) |
| GET | `/stores/{storeId}/orders/{orderId}` | JWT + anggota toko (`owner`/`staff`) | Detail pesanan (AXUM-10) |
| PATCH | `/stores/{storeId}/orders/{orderId}` | JWT + `owner` toko | Ubah pesanan + efek stok/finansial (AXUM-10) |
| GET/POST | `/stores/{storeId}/fixed-expense-templates` | JWT + anggota toko (`owner`/`staff`) | Daftar/buat template pengeluaran tetap (FIN-03A) |
| GET/PATCH | `/stores/{storeId}/fixed-expense-templates/{templateId}` | JWT + anggota toko (`owner`/`staff`) | Detail/ubah template pengeluaran tetap (FIN-03A) |
| POST | `/stores/{storeId}/fixed-expense-templates/{templateId}/activate` | JWT + anggota toko (`owner`/`staff`) | Aktifkan lagi template dengan Continue Recurrence (FIN-03A) |
| POST | `/stores/{storeId}/fixed-expense-templates/{templateId}/deactivate` | JWT + anggota toko (`owner`/`staff`) | Nonaktifkan generation template (FIN-03A) |
| GET | `/stores/{storeId}/fixed-expense-reminders` | JWT + anggota toko (`owner`/`staff`) | Daftar reminder + generation on-demand (FIN-03A) |
| GET | `/stores/{storeId}/fixed-expense-reminders/{reminderId}` | JWT + anggota toko (`owner`/`staff`) | Detail reminder (FIN-03A) |
| POST | `/stores/{storeId}/fixed-expense-reminders/{reminderId}/confirm` | JWT + anggota toko (`owner`/`staff`) | Konfirmasi pembayaran reminder (FIN-03A) |
| GET/POST | `/stores/{storeId}/financial-accounts` | GET `owner`/`staff`, POST `owner` | Daftar/buat akun finansial toko (FIN-05) |
| GET/POST | `/stores/{storeId}/financial-categories` | GET `owner`/`staff`, POST `owner` | Daftar/buat kategori finansial toko (FIN-07) |
| PATCH | `/stores/{storeId}/financial-categories/{categoryId}` | JWT + `owner` toko | Ubah nama kategori finansial (FIN-07) |
| POST | `/stores/{storeId}/financial-categories/{categoryId}/activate` | JWT + `owner` toko | Aktifkan kembali kategori finansial (FIN-07) |
| POST | `/stores/{storeId}/financial-categories/{categoryId}/deactivate` | JWT + `owner` toko | Nonaktifkan kategori finansial (FIN-07) |
| GET/POST | `/stores/{storeId}/financial-transactions` | JWT + anggota toko (`owner`/`staff`) | Daftar/catat manual transaksi finansial (FIN-04) |
| GET | `/stores/{storeId}/financial-transactions/{transactionId}` | JWT + anggota toko (`owner`/`staff`) | Detail transaksi + cash movement (FIN-04) |
| POST | `/stores/{storeId}/financial-transactions/{transactionId}/void` | JWT + `owner` toko | Void transaksi + reversal (FIN-04) |
| POST | `/stores/{storeId}/orders/{orderId}/financial-correction` | JWT + `owner` toko | Koreksi harga/total order + replacement income (FIN-04) |

### `POST /stores` (JWT user aktif; AXUM-10)
Request: `{ "name": "...", "categoryId": 1 }` — `name` trim 1–120 karakter; `categoryId` harus ID kategori toko yang ada di `store_categories` (`400 VALIDATION_ERROR` jika nama kosong/terlalu panjang atau kategori tidak ada). Field asing (`role`, `storeId`, dll.) ditolak `400 VALIDATION_ERROR`.

Dalam **satu transaksi PostgreSQL** endpoint ini:
1. mengunci baris pengguna (`users ... FOR SHARE`) dan memastikan akun masih aktif (`401 UNAUTHENTICATED` bila tidak);
2. memvalidasi `categoryId`;
3. membuat record `stores`;
4. membuat membership `owner` di `store_members` untuk `AuthenticatedUser.user_id`;
5. memanggil `domain::finance::provision_store_defaults` untuk membuat kategori income default `Penjualan`, kategori sistem fixed expense `Other`, dan akun default `Kas`;
6. commit hanya jika seluruh langkah berhasil; kegagalan salah satu langkah me-rollback toko, membership, dan default.

`201`: `{ "store": { "id": "uuid", "name": "...", "categoryId": 1, "createdAt": "...", "updatedAt": "..." }, "membership": { "role": "owner" } }`.
Error: `400 VALIDATION_ERROR` · `401 UNAUTHENTICATED` · `500 INTERNAL_ERROR` (kegagalan provisioning/database; tidak ada baris parsial yang tersimpan). Registrasi publik tetap tidak membuat toko/membership/default secara implisit.

### `GET /stores/{storeId}` (anggota toko)
`200`: `{ "store": { "id": "uuid", "name": "...", "categoryId": 1, "createdAt": "...", "updatedAt": "..." }, "membership": { "role": "owner" | "staff" } }`.
`400 VALIDATION_ERROR` `storeId` bukan UUID · `401 UNAUTHENTICATED` tanpa/token invalid/akun nonaktif · `404 NOT_FOUND` bukan anggota toko atau toko tidak ada.

### `PATCH /stores/{storeId}` (owner toko)
Request: `{ "name": "..." }` (trim, 1–120 karakter). Field asing (`storeId`, `role`, dll.) ditolak `400 VALIDATION_ERROR`.
`200`: `{ "store": Store }`. `400` validasi · `401` · `403` role `staff` (anggota tanpa permission manage) · `404` bukan anggota toko atau toko tidak ada.

### Catatan verifikasi keamanan (AXUM-07)
- AuthN (JWT HS256, signature, expiration, klaim `role` vs `platform_role`, akun nonaktif), Platform AuthZ (`/users` hanya admin), rate limiter (`register`/`login`/`refresh` → `429` + `Retry-After` tanpa efek samping DB), dan CORS dev/production diaudit tanpa bug; cakupan test ditambah di `backend/tests/axum_store_security.rs` (PostgreSQL nyata, TLS).
- Perubahan membership/role di `store_members` langsung memengaruhi request berikutnya tanpa perlu token baru; token JWT tetap stateless dan hanya membawa identitas + platform role.

### Hardening authorization atomik (AXUM-08)
- **Audit:** satu-satunya permukaan store-scoped di router Axum adalah `GET/PATCH /api/v1/stores/{storeId}`. Sebelum AXUM-08, `authorize_store_member` membaca `store_members` lalu query `stores` dijalankan terpisah (dan `PATCH` melakukan `UPDATE` terpisah), sehingga membership yang dicabut/diturunkan di antara cek dan operasi masih dapat disusupi mutasi (TOCTOU). Pengecekan `is_active` hanya ada di extractor `AuthenticatedUser`. Endpoint bisnis legacy di server sinkron memakai token sesi opaque yang terikat `store_id` dan belum memakai `store_members`; tidak diubah dan berada di luar scope AXUM-08.
- **Implementasi:** `StoreAccessRepository` (PostgreSQL + in-memory parity) menjadi jalur tunggal otorisasi toko.
  - `GET`: satu query `users LEFT JOIN store_members LEFT JOIN stores` sehingga status akun, keanggotaan/role, dan data toko dibaca dari snapshot yang sama. Akun nonaktif → `401`, bukan anggota → `404` (AXUM-09), data toko hilang → `404`.
  - `PATCH`: transaksi PostgreSQL dengan urutan lock tetap `users` (`SELECT is_active ... FOR SHARE`) → `store_members` (`SELECT ... FOR UPDATE`) → `stores` (`UPDATE ... RETURNING`). Role diperiksa terhadap matriks izin (`owner` untuk manage; `owner`/`staff` untuk view) di dalam transaksi; transaksi hanya commit setelah `UPDATE` sukses. Penolakan otorisasi mengembalikan `401`/`403`/`404` tanpa mutasi database.
- **Semantik konkurensi:** revocation/role change yang commit sebelum mutasi memperoleh lock akan membuat mutasi ditolak (`404` bila membership sudah dicabut, `403` bila role diturunkan); jika mutasi memperoleh lock lebih dulu, mutasi selesai dan commit sebelum revocation/role change berlaku. Deaktivasi akun yang commit lebih dulu membuat mutasi ditolak `401` meskipun extractor sempat membaca user aktif. Kontrak request/response tidak berubah selain semantik non-member menjadi `404` (AXUM-09).
- **Test:** `backend/tests/axum_store_security.rs` mencakup skenario konkuren dengan transaksi/koneksi PostgreSQL terpisah: pencabutan membership vs `PATCH`, demosi/promosi role vs `PATCH`, dan deaktivasi akun vs `PATCH`; unauthorized tidak mengubah nama maupun `updated_at` toko.

### Fondasi otorisasi multi-tenant (AXUM-09)
- `StoreContext { user_id, store_id, role }` dibangun hanya setelah `AuthenticatedUser` (JWT) dan keanggotaan `store_members` diverifikasi database; JWT tetap tidak memuat `store_id`/role toko.
- `StoreAuthorizationService` independen dari Axum menerima identitas user, `store_id`, dan operasi (`ViewStore`/`ManageStore`/`ViewOrder`), lalu memeriksa pasangan `user_id`/`store_id` melalui repository pada setiap panggilan tanpa cache membership/role.
- Extractor `VerifiedStore` mengambil `storeId` dari nested route `/stores/{storeId}/...` dan memverifikasi ke database sebelum handler menerima `StoreContext`; body/query tidak dapat mengganti `storeId` atau role.
- Repository order minimum (`get_order_for_member`) memfilter `orders.id` bersama `orders.store_id` dan keanggotaan dalam query yang sama; pesanan toko lain, tidak ada, atau pemanggil non-member menghasilkan `404` (service `get_order`; endpoint HTTP order aktif sejak AXUM-10 di `/api/v1/stores/{storeId}/orders*`). `orderId`/`storeId` bukan UUID → `400 VALIDATION_ERROR`.
- Mutasi sensitif (`PATCH`) tetap menjalankan validasi membership/role + `UPDATE` dalam transaksi yang sama dengan lock order `users` → `store_members` → `stores`; `StoreContext` dari extractor tidak pernah dipercaya sebagai bukti otorisasi akhir.

### Integrasi order & pembuatan toko Axum (AXUM-10)
- Empat route nested `/api/v1/stores/{storeId}/orders*` aktif di router Axum; detail kontrak, matriks permission, isolasi tenant, dan efek FIN-02 ada di bagian **Pesanan**.
- Setiap operasi order membuka transaksi PostgreSQL dan menjalankan `StoreAuthorizationService::authorize_locked` di dalam transaksi yang sama sebelum query/mutasi: lock `users` (`FOR SHARE`) → `store_members` (`FOR UPDATE`) → query/mutasi order. Pencabutan membership, demosi role, atau deaktivasi akun yang commit lebih dulu menolak operasi (`404`/`403`/`401`) tanpa mutasi. Tidak ada cache membership/role.
- Query order (list/detail/update) selalu dibatasi `store_id`; pesanan toko lain atau tidak ada → `404`. Domain sales/finance FIN-02 yang sudah teruji dipanggil di dalam transaksi tersebut sehingga perubahan status, stok, income, dan cash inflow tetap atomik/idempoten.
- `POST /api/v1/stores` memanggil `domain::finance::provision_store_defaults` di transaksi pembuatan toko + membership `owner`; kegagalan provisioning me-rollback semuanya.
- Migration `0010_stock_movement_actor_store_members.sql` memperbarui trigger `stock_movements_integrity` agar `created_by` validasi melalui `store_members` toko produk (fallback `users.store_id` hanya untuk data legacy); runtime Axum tidak membaca `users.store_id`.
- Test integrasi PostgreSQL melalui router Axum aktif: `backend/tests/axum_orders_finance.rs` (provisioning toko sukses/gagal rollback, matriks role & isolasi tenant, siklus order + income/inflow FIN-02, rollback/retry, race pencabutan membership).

---

## Pengeluaran Tetap (FIN-03A — PostgreSQL)

Status: **aktif** di router Axum. Semua route berada di bawah `/api/v1/stores/{storeId}/fixed-expense-*`, memakai JWT `AuthenticatedUser` + `store_members` (owner **dan** staff boleh melakukan semua operasi), dan menjalankan verifikasi otorisasi di dalam transaksi PostgreSQL yang sama dengan query/mutasi (`users FOR SHARE` → `store_members FOR UPDATE`). `storeId`, `templateId`, dan `reminderId` hanya diambil dari path; ID bukan UUID → `400 VALIDATION_ERROR`; body memakai `deny_unknown_fields` (`storeId`/`role`/`timezone` di body ditolak `400`). Non-member atau resource toko lain → `404 NOT_FOUND`; akun nonaktif/token invalid → `401 UNAUTHENTICATED`.

### Template dan recurrence
- `Template`: `{ "id", "storeId", "name", "estimatedAmount", "expenseCategoryId", "cycleStartDate", "frequency", "isActive", "createdAt", "updatedAt" }`; `cycleStartDate`/tanggal response berformat `YYYY-MM-DD`; `frequency` = `weekly` | `monthly` | `yearly`.
- Template hanya menerima kategori milik toko yang sama dengan `transaction_type = expense` dan `expense_type = fixed` yang aktif (`400 VALIDATION_ERROR` field `expenseCategoryId` untuk kategori salah/toko lain/tidak ada/tidak aktif). `estimatedAmount` wajib integer positif; `name` trim 1–120 karakter.
- `cycleStartDate` adalah due date occurrence pertama; tidak ada occurrence sebelum tanggal ini. Recurrence memakai PostgreSQL `DATE`/kalender: weekly +7 hari kalender; monthly mempertahankan preferred day anchor dan clamp ke akhir bulan tujuan; yearly mempertahankan preferred month/day anchor dan clamp (mis. 29 Feb → 28 Feb tahun non-kabisat → 29 Feb tahun kabisat berikutnya). Anchor asli tidak pernah dihitung ulang dari hasil clamp sehingga tidak drift.
- Perubahan konfigurasi (`PATCH`) hanya memengaruhi reminder yang belum terbentuk; snapshot reminder yang sudah ada tidak pernah diubah. `PATCH` menerima kombinasi field `name`, `estimatedAmount`, `expenseCategoryId`, `cycleStartDate`, `frequency` (minimal satu; nilai `null` ditolak `400`).
- Deaktivasi menghentikan generation baru tanpa mengubah reminder historis. Reaktivasi memakai **Continue Recurrence**: anchor dan jadwal semula dipertahankan, termasuk generation catch-up occurrence eligible yang terlewat selama nonaktif.

### Reminder, generation, dan timezone
- `Reminder`: `{ "id", "storeId", "templateId", "dueDate", "snapshotName", "snapshotEstimatedAmount", "snapshotExpenseCategoryId", "status", "actualTransactionId", "confirmedAt", "createdAt", "updatedAt" }`; `status` = `pending` | `overdue` | `confirmed`. Nilai `null` untuk `actualTransactionId`/`confirmedAt` sebelum konfirmasi.
- Generation bersifat **on-demand** (tanpa scheduler): dijalankan setiap `GET` daftar/detail reminder dan konfirmasi di dalam konteks toko yang sudah diotorisasi. Occurrence eligible saat tanggal lokal pengguna `today >= due_date - 7 hari kalender` (termasuk tepat H-7); semua occurrence eligible yang terlewat dikejar, termasuk yang sudah lewat jatuh tempo. Unique database `(template_id, due_date)` + `ON CONFLICT DO NOTHING` aman untuk request bersamaan.
- Tanggal lokal `today` dihitung di SQL memakai `users.timezone` milik pengguna terautentikasi (`now() AT TIME ZONE timezone`), tanpa mengubah session timezone koneksi pooled. Timezone tidak diambil dari IP/header/server.
- Status dibaca/dibentuk: `today <= due_date` → `pending`; `today > due_date` → `overdue`; setelah konfirmasi berhasil → `confirmed`. `overdue` hanya penanda lewat jatuh tempo (bukan lunas/gagal). Status `pending`/`overdue` di-refresh mengikuti tanggal lokal pembaca; reminder `confirmed` tidak diubah.

| Method | Path | Request / Query | Response |
| --- | --- | --- | --- |
| GET | `/stores/{storeId}/fixed-expense-templates` | – | `200 { "data": [Template] }` |
| POST | `/stores/{storeId}/fixed-expense-templates` | `{ "name", "estimatedAmount", "expenseCategoryId", "cycleStartDate", "frequency" }` | `201 Template` |
| GET | `/stores/{storeId}/fixed-expense-templates/{templateId}` | – | `200 Template` |
| PATCH | `/stores/{storeId}/fixed-expense-templates/{templateId}` | kombinasi `name`/`estimatedAmount`/`expenseCategoryId`/`cycleStartDate`/`frequency` | `200 Template` |
| POST | `/stores/{storeId}/fixed-expense-templates/{templateId}/activate` | tanpa body | `200 Template` (`isActive: true`) |
| POST | `/stores/{storeId}/fixed-expense-templates/{templateId}/deactivate` | tanpa body | `200 Template` (`isActive: false`) |
| GET | `/stores/{storeId}/fixed-expense-reminders` | query opsional `status=pending|overdue|confirmed` | `200 { "data": [Reminder], "meta": { "total", "today", "timezone" } }` |
| GET | `/stores/{storeId}/fixed-expense-reminders/{reminderId}` | – | `200 Reminder` |
| POST | `/stores/{storeId}/fixed-expense-reminders/{reminderId}/confirm` | `{ "actualAmount", "transactionDate", "description", "accountId" }` | `200 Reminder` (`status: "confirmed"`) |

### Konfirmasi pembayaran
Request: `actualAmount` integer positif (boleh berbeda dari `snapshotEstimatedAmount`), `transactionDate` tanggal valid `YYYY-MM-DD`, `description` trim 1–2000 karakter, `accountId` UUID akun toko yang sama dan aktif. Tidak ada pemilihan akun default otomatis; `accountId` wajib dari body.

Dalam **satu transaksi PostgreSQL** (setelah otorisasi, refresh reminder, dan lock reminder `FOR UPDATE`), konfirmasi:
1. Menolak reminder yang sudah `confirmed` → `409 CONFLICT` (tidak ada transaksi/movement ganda). Unique constraint `(actual_transaction_id)` menjadi perlindungan database terakhir.
2. Memvalidasi kategori snapshot masih ada, `expense`/`fixed`, dan aktif untuk toko (`409 CONFLICT` bila tidak valid) serta akun toko yang sama/aktif (`400 VALIDATION_ERROR` field `accountId` bila tidak ada/tidak aktif/toko lain).
3. Membuat satu `financial_transactions` (`transaction_type = 'expense'`, `source_type = 'manual'`, `expense_type = 'fixed'`, nominal `actualAmount`, kategori snapshot, `description`, `created_by` pengguna, `occurred_at` = `transactionDate` pada timezone pengguna, `due_date` = due date reminder).
4. Membuat satu `financial_cash_movements` `direction = 'outflow'` dengan nominal/akun/`occurred_at` yang sama sesuai fondasi FIN-01/FIN-02.
5. Mengubah reminder menjadi `confirmed` dengan `actual_transaction_id` dan `confirmed_at`; snapshot (`snapshotName`, `snapshotEstimatedAmount`, `snapshotExpenseCategoryId`, `dueDate`) tidak diubah.

Kegagalan salah satu insert atau update me-rollback seluruh transaksi sehingga reminder tetap `pending`/`overdue` dan tidak ada transaksi/movement parsial. Membuka/melihat reminder tidak pernah membuat transaksi. Error: `400 VALIDATION_ERROR` (input tidak valid, `accountId` tidak ditemukan/tidak aktif/toko lain, ID path bukan UUID) · `401 UNAUTHENTICATED` · `404 NOT_FOUND` (reminder/template/store tidak ada, non-member, lintas toko) · `409 CONFLICT` (sudah dikonfirmasi, kategori tidak lagi valid) · `500 INTERNAL_ERROR` (kegagalan database dengan rollback penuh). `403 FORBIDDEN` hanya berlaku untuk role anggota yang tidak berizin; FIN-03A mengizinkan `owner` dan `staff`.

### Database (migration 0011)
`0011_fixed_expense_templates_reminders.sql` menambahkan `users.timezone` (NOT NULL default `Asia/Jakarta`, validasi trigger terhadap `pg_timezone_names`), tabel `fixed_expense_templates` dan `fixed_expense_reminders`, composite FK tenant-scoping (`(expense_category_id, store_id)`, `(template_id, store_id)`, `(snapshot_expense_category_id, store_id)`, `(actual_transaction_id, store_id)`), unique `(template_id, due_date)` dan unique `actual_transaction_id`, constraint status/`actual_transaction_id`/`confirmed_at`, trigger kategori fixed yang berlaku, serta index query reminder per toko/status/due date. Migration historis tidak diubah.

Test integrasi PostgreSQL nyata: `backend/tests/fin03a_fixed_expense.rs` (lifecycle/generation/catch-up/konkuren, timezone pengguna, validasi & otorisasi tenant, konfirmasi atomik + rollback + duplikat konkuren). Unit test recurrence: `backend/src/domain/fixed_expense.rs`.

---

## Akun Finansial (FIN-05 — PostgreSQL)

Status: **aktif** di router Axum. Semua route berada di bawah `/api/v1/stores/{storeId}/financial-accounts`, memakai JWT `AuthenticatedUser` + `store_members`, dan menjalankan verifikasi otorisasi di dalam transaksi PostgreSQL yang sama dengan query/mutasi (`authorize_locked`: `users FOR SHARE` → `store_members FOR UPDATE` → resource). `storeId` hanya diambil dari path; ID bukan UUID → `400 VALIDATION_ERROR`. Body memakai `deny_unknown_fields` (`storeId`/`isDefault`/`isActive`/`id`/timestamp audit/field asing ditolak `400`). Non-member atau toko tidak ada → `404 NOT_FOUND`; anggota dengan role tidak berizin → `403 FORBIDDEN`; akun nonaktif/token invalid → `401 UNAUTHENTICATED`.

| Method | Path | Request / Query | Response |
| --- | --- | --- | --- |
| GET | `/stores/{storeId}/financial-accounts` | query opsional `isActive=true|false`; default semua akun toko | `200 { "data": [FinancialAccount] }` |
| POST | `/stores/{storeId}/financial-accounts` | `{ "name", "accountType", "openingBalance"?, "openingBalanceAt"? }` | `201 { "account": FinancialAccount }` |

`FinancialAccount`:
```json
{
  "id": "uuid", "storeId": "uuid", "name": "Rekening Operasional",
  "accountType": "bank", "openingBalance": 0,
  "openingBalanceAt": "2027-01-01T00:00:00Z",
  "isActive": true, "isDefault": false,
  "createdAt": "2027-01-01T00:00:00Z", "updatedAt": "2027-01-01T00:00:00Z"
}
```

### Aturan dan validasi
- `accountType` wajib enum persis `cash`, `bank`, atau `ewallet` (sama dengan check `financial_accounts_account_type_check`), dipetakan ke kolom `account_type`; response mengembalikan nilai kolom database sebagai `accountType`. Metode pembayaran UI (mis. QRIS/COD/Transfer Bank) tidak dikirim langsung ke `accountType`.
- `name` wajib, di-trim, 1–100 karakter. `openingBalance` integer rupiah ≥ 0, default `0`. `openingBalanceAt` opsional timestamp ISO-8601 valid (tanggal, waktu, zona `Z`/offset); jika tidak dikirim memakai waktu database saat insert; nilai eksplisit dipertahankan.
- Akun baru selalu `isActive = true` dan `isDefault = false`. Pembuatan akun tidak pernah mengubah/mengambil alih akun default (`Kas`) hasil provisioning FIN-02; pengelolaan default bukan bagian FIN-05. Tidak ada endpoint update/delete/transfer akun.
- Daftar dan create dibatasi `store_id` path; daftar diurutkan `created_at ASC` lalu `id ASC` sebagai tie-breaker stabil. Filter `isActive` diterapkan pada SQL bersama `store_id`. Owner dan staff dapat melihat akun aktif maupun nonaktif; hanya owner yang dapat membuat akun.
- Create berjalan dalam satu transaksi PostgreSQL setelah `authorize_locked`; response berasal dari `RETURNING` row yang tersimpan (termasuk default database). Dua create bersamaan boleh membuat dua akun berbeda; schema tidak mendefinisikan nama unik.

### Error FIN-05
- `400 VALIDATION_ERROR`: UUID path, query `isActive` bukan `true`/`false`, nama kosong/>100, tipe akun invalid, saldo negatif/non-integer, timestamp invalid, atau field asing/terlarang.
- `401 UNAUTHENTICATED`: token tidak ada/invalid/kedaluwarsa atau akun nonaktif.
- `403 FORBIDDEN`: `staff` mencoba membuat akun.
- `404 NOT_FOUND`: toko tidak ada atau pengguna bukan anggota toko.
- `500 INTERNAL_ERROR`: kegagalan database tanpa detail internal.

### Database dan test
- Memakai tabel `financial_accounts` dari migration `0006` + kolom `is_default`/partial unique index `financial_accounts_store_default_key` dari migration `0009`; tidak ada migration baru dan migration historis tidak diubah.
- Test integrasi PostgreSQL nyata melalui router Axum: `backend/tests/fin05_financial_accounts.rs` (create cash/bank/ewallet + respons/row DB, default `openingBalance`/`openingBalanceAt`, nilai eksplisit, default FIN-02 tetap utuh, list + filter `isActive`, otorisasi owner/staff, non-member/lintas toko `404`, validasi input tanpa row parsial, create bersamaan).

---

## Kategori Finansial (FIN-07 — PostgreSQL)

Status: **aktif** di router Axum. Semua route berada di bawah `/api/v1/stores/{storeId}/financial-categories`, memakai JWT `AuthenticatedUser` + `store_members`, dan menjalankan otorisasi di dalam transaksi PostgreSQL yang sama dengan query/mutasi (`authorize_locked`: `users FOR SHARE` → `store_members FOR UPDATE` → row kategori `FOR UPDATE` untuk mutasi). `storeId` dan `categoryId` hanya diambil dari path; ID bukan UUID → `400 VALIDATION_ERROR`. Body memakai `deny_unknown_fields`. Non-member atau toko tidak ada → `404 NOT_FOUND`; kategori tidak ada atau milik toko lain → `404 NOT_FOUND`; anggota dengan role tidak berizin → `403 FORBIDDEN`; akun nonaktif/token invalid → `401 UNAUTHENTICATED`.

| Method | Path | Request / Query | Response |
| --- | --- | --- | --- |
| GET | `/stores/{storeId}/financial-categories` | query opsional `transactionType=income\|expense`, `expenseType=fixed\|variable`, `isActive=true\|false` | `200 { "data": [FinancialCategory] }` |
| POST | `/stores/{storeId}/financial-categories` | `{ "name", "transactionType", "expenseType"? }` | `201 { "category": FinancialCategory }` |
| PATCH | `/stores/{storeId}/financial-categories/{categoryId}` | `{ "name" }` | `200 { "category": FinancialCategory }` |
| POST | `/stores/{storeId}/financial-categories/{categoryId}/activate` | tanpa body | `200 { "category": FinancialCategory }` (`isActive: true`) |
| POST | `/stores/{storeId}/financial-categories/{categoryId}/deactivate` | tanpa body | `200 { "category": FinancialCategory }` (`isActive: false`) |

`FinancialCategory`:
```json
{
  "id": "uuid", "storeId": "uuid", "name": "Kemasan",
  "transactionType": "expense", "expenseType": "variable",
  "isSystem": false, "isActive": true, "isDefault": false,
  "createdAt": "2027-01-01T00:00:00Z", "updatedAt": "2027-01-01T00:00:00Z"
}
```

### Aturan dan validasi
- Klasifikasi kategori permanen: `income` wajib `expenseType` tidak dikirim atau `null`; `expense` wajib `expenseType = fixed` atau `variable`. `PATCH` hanya menerima `name` sehingga `transactionType`/`expenseType` atau field asing ditolak `400 VALIDATION_ERROR`.
- `name` wajib, di-trim, 1–100 karakter (batas yang sama dengan check database). Kategori baru selalu `isSystem = false`, `isActive = true`, `isDefault = false`; field `id`/`storeId`/`isSystem`/`isActive`/`isDefault`/`createdAt`/`updatedAt` ditolak di body. Nama duplikat dalam satu toko diizinkan karena schema tidak mendefinisikan unique nama.
- Kategori sistem (`is_system = true`, mis. `Penjualan` hasil provisioning FIN-02 dan `Other` hasil provisioning FIN-08) tetap dapat dibaca, tetapi rename/activate/deactivate ditolak `409 CONFLICT`. `isSystem`/`isDefault` tidak dapat ditulis client; kategori `Other` adalah sistem fixed expense aktif non-default, bukan kategori default expense (`isDefault = false`).
- `activate`/`deactivate` bersifat idempotent dengan row/ID yang sama; status yang sama dikembalikan tanpa mengubah `updated_at`. Tidak ada endpoint delete: kategori nonaktif tetap tersimpan agar FK transaksi/template historis tidak rusak, dan tetap muncul di daftar default (tanpa filter `isActive`).
- List dibatasi `store_id` dan diurutkan `transaction_type ASC`, `expense_type ASC NULLS FIRST`, `name ASC`, `id ASC` untuk hasil stabil. Bila `expenseType` dikirim tanpa `transactionType`, hasil dibatasi `transaction_type = 'expense'`; `expenseType` bersama `transactionType=income` ditolak `400 VALIDATION_ERROR`. Filter/query tidak dikenal ditolak `400`.
- Kategori nonaktif tetap ditolak sebagai `categoryId` transaksi manual FIN-04/template FIN-03A oleh validasi yang sudah ada; kategori variable aktif dipakai FIN-04 untuk expense variable, kategori fixed aktif dipakai FIN-03A untuk template.

### Error FIN-07
- `400 VALIDATION_ERROR`: UUID path, filter/query tidak valid, nama kosong/>100, klasifikasi invalid, atau field asing/terlarang.
- `401 UNAUTHENTICATED`: token tidak ada/invalid/kedaluwarsa atau akun nonaktif.
- `403 FORBIDDEN`: `staff` mencoba create/rename/activate/deactivate.
- `404 NOT_FOUND`: toko tidak ada/bukan anggota, atau kategori tidak ada/bukan milik toko pada path.
- `409 CONFLICT`: mutasi kategori sistem atau pelanggaran integritas kategori.
- `500 INTERNAL_ERROR`: kegagalan database tanpa detail internal (rollback penuh).

### Database dan test
- Memakai tabel `financial_categories` dari migration `0006` + kolom `is_default`/partial unique index dari migration `0009`; tidak ada migration baru dan migration historis tidak diubah.
- Test integrasi PostgreSQL nyata melalui router Axum: `backend/tests/fin07_financial_categories.rs` (create income/fixed/variable + row DB, atribut default/sistem `Penjualan`, kategori sistem `Other` dari provisioning FIN-08, list/urutan/filter/kombinasi, rename dan aktivasi/deaktivasi idempotent, penolakan kategori sistem `409`, otorisasi owner/staff, non-member/lintas toko `404`, validasi tanpa row parsial, integrasi kategori variable dengan FIN-04 dan fixed dengan FIN-03A termasuk kategori nonaktif, konkurensi rename, rollback kegagalan DB terinjeksi).

---

## Kategori Sistem Fixed Expense `Other` (FIN-08 — PostgreSQL)

Status: **aktif** tanpa endpoint baru; memakai route kategori FIN-07 dan template/reminder FIN-03A.

- Setiap toko memiliki tepat satu kategori sistem fixed expense bernama tepat `Other` dengan `transactionType = expense`, `expenseType = fixed`, `isSystem = true`, `isActive = true`, dan `isDefault = false`. Kategori ini adalah fallback yang valid untuk `expenseCategoryId` template pengeluaran tetap dan tidak dapat diubah namanya atau dinonaktifkan lewat FIN-07 (`409 CONFLICT`).
- Provisioning toko baru lewat `POST /api/v1/stores` membuat `Penjualan` (income, system/default/active), `Other` (expense/fixed, system/active/non-default), dan akun `Kas` (cash/default/active) dalam satu transaksi yang sama dengan toko dan membership `owner`; kegagalan salah satu default me-rollback seluruhnya.
- Backfill migration `0014_default_fixed_expense_category_other.sql` menambahkan `Other` hanya untuk toko yang belum memiliki row target dengan kriteria `name = 'Other'`, `transaction_type = 'expense'`, `expense_type = 'fixed'`, dan `is_system = true` pada `store_id` yang sama. Kategori user non-system bernama `Other` tidak diubah dan tidak dianggap target seed. Unique partial index `financial_categories_system_other_fixed_key` hanya membatasi duplikat kategori sistem `Other` fixed per toko; kategori lain/user categories tetap bebas.
- Alur penggunaan: `GET /api/v1/stores/{storeId}/financial-categories?transactionType=expense&expenseType=fixed&isActive=true` mengembalikan `Other` beserta `id`; client mengirim `id` tersebut sebagai `expenseCategoryId` ke `POST /api/v1/stores/{storeId}/fixed-expense-templates`. Template hanya menyimpan konfigurasi recurrence ke `fixed_expense_templates`; ia **belum** membuat `financial_transactions` atau `financial_cash_movements`. Reminder yang terbentuk juga belum menjadi transaksi. Baru saat konfirmasi pembayaran reminder FIN-03A dijalankan, sistem membuat actual fixed expense dan cash movement outflow secara atomik memakai kategori snapshot dari template.
- Isolasi tenant: `Other` toko lain tidak terlihat pada listing FIN-07 toko sendiri dan ditolak `400 VALIDATION_ERROR` bila dipakai sebagai `expenseCategoryId` template lintas toko.
- Test integrasi PostgreSQL nyata melalui router Axum: `backend/tests/fin08_default_fixed_expense_category.rs` (backfill idempotent untuk toko tanpa target, kategori user `Other` utuh, target existing tidak diduplikasi, provisioning toko baru + atribut locked rule, rollback kegagalan insert `Other`, unique index menolak duplikat sistem `Other` tanpa membatasi kategori user/lain, integrasi FIN-07 + FIN-03A tanpa expense dini, konfirmasi reminder membuat fixed expense/outflow dengan kategori snapshot, isolasi tenant).

---

## Transaksi Finansial & Koreksi Order (FIN-04 — PostgreSQL)

Status: **aktif** di router Axum. Semua route berada di bawah `/api/v1/stores/{storeId}`, memakai JWT `AuthenticatedUser` + `store_members`, dan menjalankan verifikasi otorisasi di dalam transaksi PostgreSQL yang sama dengan query/mutasi (`authorize_locked`: `users FOR SHARE` → `store_members FOR UPDATE` → resource). `storeId`, `transactionId`, dan `orderId` hanya diambil dari path; ID bukan UUID → `400 VALIDATION_ERROR`. Body memakai `deny_unknown_fields` (`storeId`/role/field asing ditolak `400`). Non-member, toko/resource tidak ada, atau resource milik toko lain → `404 NOT_FOUND`; anggota dengan role tidak berizin → `403 FORBIDDEN`; akun nonaktif/token invalid → `401 UNAUTHENTICATED`.

| Method | Path | Request / Query | Response |
| --- | --- | --- | --- |
| GET | `/stores/{storeId}/financial-transactions` | query opsional `transactionType` (`income`/`expense`), `expenseType` (`fixed`/`variable`), `status` (`posted`/`void`), `from=YYYY-MM-DD`, `to=YYYY-MM-DD`, `page`, `limit` | `200 { "data": [Transaction], "meta": { "page", "limit", "total" } }` |
| GET | `/stores/{storeId}/financial-transactions/{transactionId}` | – | `200 { "transaction": Transaction, "cashMovements": [CashMovement] }` |
| POST | `/stores/{storeId}/financial-transactions` | `{ "transactionType", "expenseType"?, "categoryId", "amount", "description", "occurredAt", "accountId" }` | `201 { "transaction": Transaction, "cashMovement": CashMovement }` |
| POST | `/stores/{storeId}/financial-transactions/{transactionId}/void` | `{ "reason" }` | `200 { "transaction": Transaction, "reversalMovements": [CashMovement] }` |
| POST | `/stores/{storeId}/orders/{orderId}/financial-correction` | `{ "reason", "expectedUpdatedAt", "items": [{ "orderItemId", "unitPrice" }], "cashAdjustment"? }` | `200 { "order": Order, "voidedTransaction": Transaction, "replacementTransaction": Transaction, "reversalMovements": [CashMovement], "correctionMovements": [CashMovement] }` |

### Bentuk data

`Transaction`:
```json
{
  "id": "uuid", "storeId": "uuid", "categoryId": "uuid", "createdBy": "uuid",
  "transactionType": "income", "sourceType": "manual", "expenseType": null,
  "orderId": null, "amount": 150000, "description": "Penjualan manual",
  "occurredAt": "2026-12-30T17:30:00Z", "dueDate": null,
  "status": "posted", "voidedAt": null, "voidedBy": null, "voidReason": null,
  "createdAt": "2026-12-30T17:31:00Z", "updatedAt": "2026-12-30T17:31:00Z"
}
```
`sourceType` = `manual` | `order_completion`; `status` = `posted` | `void`; `expenseType` = `fixed` | `variable` | `null` (income selalu `null`). Metadata `voidedAt`/`voidedBy`/`voidReason` bernilai `null` saat `posted` dan terisi setelah void.

`CashMovement`:
```json
{
  "id": "uuid", "storeId": "uuid", "transactionId": "uuid", "accountId": "uuid",
  "createdBy": "uuid", "direction": "inflow", "amount": 150000,
  "occurredAt": "2026-12-30T17:30:00Z", "reversalOfId": null,
  "createdAt": "2026-12-30T17:31:00Z"
}
```
`direction` = `inflow` | `outflow`; `reversalOfId` menunjuk movement asal untuk baris reversal.

### Daftar dan detail transaksi (owner + staff)

- List dibatasi `store_id` path, diurutkan `occurred_at DESC` lalu `id DESC` sebagai tie-breaker stabil. `from`/`to` adalah tanggal inklusif berdasarkan kalender `users.timezone` pengguna terautentikasi (tanpa mengubah session timezone koneksi); `from > to` atau tanggal tidak valid → `400 VALIDATION_ERROR`. `page` default `1` (1–100000), `limit` default `20` (1–100); filter di luar enum → `400 VALIDATION_ERROR`. Filter kategori tidak tersedia pada FIN-04.
- Detail mengembalikan transaksi beserta **seluruh** cash movement transaksi tersebut (movement asal dan reversal) agar jejak koreksi terlihat.

### Pencatatan manual income / expense variable (owner + staff)

- `transactionType = "income"`: `expenseType` tidak boleh dikirim (atau harus tidak ada), kategori harus `income` tanpa `expense_type` aktif milik toko, dan server membuat cash movement `inflow`.
- `transactionType = "expense"`: `expenseType` wajib `"variable"`; `"fixed"` ditolak `400 VALIDATION_ERROR` (fixed expense tetap melalui konfirmasi reminder FIN-03A); kategori harus `expense`/`variable` aktif milik toko dan server membuat cash movement `outflow`.
- `amount` integer > 0; `description` trim 1–2000 karakter; `occurredAt` timestamp ISO-8601 valid dengan tanggal, waktu, dan zona (`Z` atau offset); `categoryId` dan `accountId` UUID. `accountId` wajib eksplisit (tidak ada pemilihan akun default otomatis) dan akun harus aktif serta milik toko yang sama; kategori juga harus aktif dan milik toko yang sama. Pelanggaran → `400 VALIDATION_ERROR` dengan field terkait.
- Dalam satu transaksi PostgreSQL, server membuat `financial_transactions` (`source_type = 'manual'`, `order_id = NULL`, `status = 'posted'`) lalu `financial_cash_movements` pada akun tersebut dengan nominal dan `occurred_at` sama. Kegagalan salah satu insert me-rollback keduanya (tidak ada baris parsial).

### Void transaksi dan reversal (owner saja)

- Body: `{ "reason": "Salah nominal" }`; `reason` wajib, trim 1–1000 karakter. Staff → `403 FORBIDDEN`.
- Dalam satu transaksi PostgreSQL, service mengunci transaksi target `FOR UPDATE` dengan filter `id` + `store_id`, menolak transaksi tidak ada/lintas toko dengan `404`, dan menolak transaksi berstatus `void` dengan `409 CONFLICT`.
- Untuk setiap cash movement asal (`reversal_of_id IS NULL`) yang **belum** memiliki reversal, dibuat satu reversal baru: `transaction_id`, `account_id`, dan `amount` sama; `direction` berlawanan (`inflow` → `outflow`, `outflow` → `inflow`); `reversal_of_id` menunjuk movement asal; `occurred_at = now()` waktu koreksi; `created_by` pengguna yang meminta void. Movement asal tidak diubah/dihapus.
- Jika sebagian movement sudah direversal sebelumnya, hanya movement asal yang belum dibalik yang dibuatkan reversal; jika transaksi tidak memiliki cash movement, transaksi tetap dapat di-void tanpa membuat movement buatan. Unique partial index reversal tetap mencegah reversal ganda.
- Setelah reversal, transaksi diubah menjadi `status = 'void'` dengan `voided_at = now()`, `voided_by`, dan `void_reason`. Respons hanya memuat `reversalMovements` yang dibuat oleh request ini; detail transaksi menampilkan seluruh movement asal + reversal.
- `source_type = 'order_completion'` tidak boleh di-void lewat endpoint generik → `409 CONFLICT`; gunakan endpoint koreksi order agar order dan ledger berubah atomik. Endpoint void tidak membuat transaksi pengganti otomatis (pengguna mencatat replacement lewat alur yang sesuai).
- Transaksi fixed expense FIN-03A dapat di-void; reminder tetap berstatus `confirmed` dengan `actualTransactionId` transaksi asal, dan template/reminder/snapshot tidak diubah.
- Request void bersamaan diserialkan oleh lock transaksi: satu berhasil (`200`), berikutnya melihat status `void` dan mendapat `409 CONFLICT` tanpa reversal ganda. Kegagalan insert reversal atau update transaksi me-rollback seluruh perubahan (`500 INTERNAL_ERROR`, detail internal tidak bocor).

### Koreksi harga order (owner saja)

Request:
```json
{
  "reason": "Harga salah input",
  "expectedUpdatedAt": "2026-12-30T10:00:00.123456Z",
  "items": [{ "orderItemId": "uuid", "unitPrice": 14000 }],
  "cashAdjustment": {
    "amount": 6000,
    "accountId": "uuid",
    "occurredAt": "2026-12-30T11:00:00Z"
  }
}
```
- `reason` trim 1–1000 karakter; `items` 1–100 item unik, `unitPrice` integer ≥ 0; minimal satu harga item harus berubah; total order setelah koreksi wajib > 0. `orderItemId` harus item milik order tersebut.
- `expectedUpdatedAt` wajib timestamp ISO-8601 valid (ambil persis dari `updatedAt` order pada `GET/PATCH`; order response menyertakan presisi mikrodetik). Nilai harus sama dengan `orders.updated_at` saat order dikunci `FOR UPDATE`; request stale/duplikat/konkuren kalah → `409 CONFLICT` tanpa perubahan parsial.
- Hanya order `completed` yang memiliki tepat satu income `order_completion` berstatus `posted` dengan nominal sama dengan `orders.total_amount` yang dapat dikoreksi. Order belum `completed`, `payment_status = 'refunded'`, income tidak sesuai, atau keadaan ledger lain yang tidak konsisten → `409 CONFLICT`.
- Hanya `unit_price` item yang diubah; `product_id`, `quantity`, status order, status pembayaran, dan stok tidak berubah. `orders.total_amount` dihitung ulang dari seluruh item tersimpan. `updatedAt` order berubah karena update.
- `cashAdjustment`:
  - order `unpaid`: tidak boleh dikirim (→ `400 VALIDATION_ERROR`); income pengganti tidak membuat cash movement.
  - order `paid` dengan total berubah: wajib dikirim; `amount` harus sama dengan selisih absolut total, `accountId` akun aktif milik toko, `occurredAt` timestamp valid. Server menentukan `adjustment_type` dari arah selisih: `refund` saat total turun, `additional_receipt` saat total naik. Nominal/akun/waktu aktual/aktor dicatat di `order_financial_cash_adjustments`.
  - order `paid` dengan total tidak berubah: `cashAdjustment` tidak boleh dikirim; tidak ada baris adjustment.
- Dalam **satu transaksi PostgreSQL**:
  1. kunci order `FOR UPDATE`, validasi status/payment/`expectedUpdatedAt`, lalu kunci income `order_completion` posted terkait dan item-item order;
  2. update `unit_price` item yang berubah, hitung ulang total, update `orders.total_amount`;
  3. simpan histori `order_financial_corrections` (order, total lama/baru, alasan, aktor, waktu, transaksi lama/pengganti) dan `order_financial_correction_items` (harga lama/baru per item yang berubah);
  4. void income lama: buat reversal untuk cash movement asal yang belum dibalik (bila order `paid`) dan set income lama `status = 'void'` dengan metadata void; income lama tetap tersimpan;
  5. buat income pengganti `source_type = 'order_completion'` berstatus `posted` dengan nominal total baru dan `order_id` sama; bila `paid`, buat cash inflow pengganti sebesar total baru pada akun cash movement asal dengan key idempotency unik yang membedakan dari income lama; bila `unpaid`, tidak ada cash movement pengganti;
  6. simpan `order_financial_cash_adjustments` bila order `paid` dan total berubah.
- Representasi cash adjustment adalah audit atas perpindahan dana aktual; tidak membuat transaksi expense/refund terpisah dan tidak menggandakan kas: reversal mengeluarkan inflow lama, inflow pengganti mencatat total baru, sehingga kas bersih = total baru. Kegagalan salah satu langkah (item/total/histori/void/reversal/replacement/adjustment) me-rollback semuanya termasuk perubahan order.
- Respons memuat `order` terbaru, `voidedTransaction`, `replacementTransaction`, `reversalMovements` (reversal cash movement lama; kosong untuk order unpaid), dan `correctionMovements` (inflow pengganti; kosong untuk order unpaid). Income pengganti dapat dikoreksi lagi lewat request baru dengan `expectedUpdatedAt` terbaru.

### Error FIN-04
- `400 VALIDATION_ERROR`: UUID path, body/field asing, enum, nominal/harga, alasan, deskripsi, tanggal/timestamp, filter, pagination, item duplikat/tidak ditemukan/tidak berubah, kategori/akun tidak valid atau tidak aktif, cash adjustment tidak lengkap/tidak sesuai.
- `401 UNAUTHENTICATED`: token tidak ada/invalid/kedaluwarsa atau akun nonaktif.
- `403 FORBIDDEN`: staff mencoba void/reversal atau koreksi order.
- `404 NOT_FOUND`: toko/transaksi/order tidak ada, bukan anggota, atau milik toko lain.
- `409 CONFLICT`: transaksi sudah void, void generik `order_completion`, order belum completed/refunded, `expectedUpdatedAt` stale, atau keadaan ledger tidak mengizinkan koreksi konsisten.
- `500 INTERNAL_ERROR`: kegagalan database; seluruh perubahan request di-rollback tanpa detail internal.

### Database (migration 0012)
`0012_financial_transaction_corrections.sql` (migration historis tidak diubah):
- mengganti `financial_transactions_order_completion_order_key` dengan unique partial index `financial_transactions_order_completion_posted_order_key` pada `(order_id)` `WHERE source_type = 'order_completion' AND status = 'posted'`, sehingga baris income lama berstatus `void` tetap tersimpan dan maksimal satu income posted per order;
- menambah unique `order_items (id, order_id)` untuk rujukan histori item tenant-scoped;
- membuat `order_financial_corrections`, `order_financial_correction_items`, dan `order_financial_cash_adjustments` dengan composite FK tenant-scoped (`orders`, `financial_transactions`, `financial_accounts`, `store_members`), check nominal/status/alasan, unique relasi koreksi, dan index query.

Test integrasi PostgreSQL nyata melalui router Axum: `backend/tests/fin04_financial_transactions.rs` (daftar/detail/filter/pagination/timezone/otorisasi, manual income & expense variable beserta penolakan tanpa row parsial, void/reversal manual/fixed/partial/tanpa movement/duplikat konkuren/rollback terinjeksi, koreksi order paid naik/turun/total sama/unpaid/refunded + histori/adjustment/rollback/konkuren).

---

## Di luar cakupan v1
- `/asisten-ai` (masih placeholder "SEGERA HADIR" di frontend).
- Reset/lupa password (halaman placeholder), verifikasi email, manajemen staf/undangan user, upload file, dan notifikasi.
- Endpoint di luar daftar ini harus disepakati dan ditambahkan ke dokumen ini terlebih dahulu.
