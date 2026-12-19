# Camera Group Display

## Membuat grup

1. Buka **Settings → Grup Kamera Display**.
2. Buat grup, misalnya `Timbangan 1` dengan slug `timbangan-1`.
3. Klik nama kamera untuk menambah atau menghapus kamera dari grup.
4. Salin URL display yang muncul.

Contoh:

```text
https://host/display/group/timbangan-1?token=...
```

URL ini tidak memerlukan login. Siapa pun yang memiliki URL dapat melihat halaman read-only tersebut. Regenerasi token mencabut URL lama.

## Perilaku event

- Semua hasil deteksi ditampilkan; status `CONFIRMED` diberi label terverifikasi, sedangkan status lain diberi label perlu verifikasi.
- Crop rectified diprioritaskan dan saran second opinion ditampilkan bila tersedia.
- Plat yang sama dalam satu grup tidak dikirim ulang selama 30 detik.
- Kamera yang sama boleh berada di beberapa grup.
- Halaman otomatis reconnect jika WebSocket terputus.
- Tidak tersedia balasan, kontrol gerbang, atau perubahan data dari halaman display.
