# Şema

## Kare akışı

```
Girdi
  │
Oyun + hikaye olayları ──► dar API ──► havuzlardan al / geri koy
  │
Fizik (60 Hz sabit adım) ──► darbe olayı ──► parçalama
  │
Animasyon + ara değer
  │
Culling ──► sıralama ──► 427x240 çizim ──► dither + büyütme ──► arayüz ──► ekran

Yan thread'ler: yükleyici, ses
```

## Varlık akışı

```
Blender / glTF + RON ──► pack: bütçe denetimi, lightmap, Voronoi, BC ──► ikili paket ──► oyun
                              └── bütçe aşımı: ret + düzeltme önerisi
```

## Havuz yaşam döngüsü

```
BOŞ ──al──► AKTİF ──çarpma / süre / uyku──► BOŞ (nesil +1)
```

## Faz bağımlılığı

```
F0 Ölçüm
 └► F1 Çekirdek
     ├► F2 Render ► F3 Varlık hattı ► F4 Işık ─────────┐
     │                    │                            │
     └► F5 Fizik ─────────┤                            │
                          ├► F6 Hikaye ► F9 Ses/kayıt ─┤
                          ├► F7 Araç ──────────────────┤
                          └► F8 Parçalama ─────────────┤
                                                       ▼
                                      F10 Örnek oyun ► F11 Devir ► F12 Kıyaslama
```

F6, F7 ve F8 hem F3'ü hem F5'i bekler. F5, F2-F4 ile paralel yürür.

| Faz | Girdi | Çıktı | Sonunda görülen |
|---|---|---|---|
| F0 | boş depo | ölçüm + CLI iskeleti | boş pencere ve süre raporu |
| F1 | F0 | havuz, arena, döngü, girdi, sistem kaydı | geçen havuz testi |
| F2 | F1 | render + ekransız kare alma | pikselli, sisli basit sahne |
| F3 | F2 | paketleyici + arka plan yükleme | Blender'dan gelen sokak |
| F4 | F3 | lightmap, probe, gölge | ışıklı gece sokağı |
| F5 | F1 | karakter, cisim, kapı, mermi | yürüyen oyuncu, devrilen kutular |
| F6 | F3, F5 | el, eşya, NPC, diyalog | pasaport kontrolü sahnesi |
| F7 | F3, F5 | araç + dönen yol | gece sürüşü |
| F8 | F3, F5 | önceden kırılmış parçalar | kırılan cam ve sandık |
| F9 | F6 | ses, kayıt, menü | kayıttan devam eden sesli oyun |
| F10 | F4, F6-F9 | sabit API, doküman, 5 dakikalık oyun | baştan sona oynanan örnek |
| F11 | F10 | tamamlanmış `yapılacakskill.md` | başka projeye verilecek dosya |
| F12 | F11 | Godot, Unity, Unreal kıyaslaması | aynı sahnenin ölçüm raporu |

## Ajan döngüsü

```
AGENTS.md ──► ilgili docs/ai sayfası ──► kod / veri yaz
                                          │
   ┌──────────────────────────────────────┘
   ▼
story-engine check ──► run --headless ──► bench ──► bütçe tuttu mu? ──evet──► bitti
   ▲                                               │ hayır
   └──────── explain <kod> ◄── düzelt ◄────────────┘
```

## Ürünler

```
story-engine deposu: motor + story-engine CLI + AGENTS.md + docs/ai
yapılacakskill.md ──► kullanıcı ──► başka proje ──► skill'i oradaki ajan yazar
```

## İçerik ekleme

```
Yeni şey lazım
   │
   ├─ hazır kit yetiyor mu? ──evet──► model + animasyon + RON ayarı
   │
   └─ hayır ──► game/src/systems/ içinde özel sistem (yapı taşlarını kullanır)

Silah / kılıç ──► Damage olayı ──► NPC, sandık, cam
Araba / tekne ──► ortak koltuk + kamera + girdi, ayrı hareket modeli
```

## Konu / satır (`yapılacaklar.md`)

| Konu | Satır |
|---|---|
| 1. Amaç | 6-19 |
| ↳ Kapsam dışı | 14-19 |
| 2. Referans görsellerden çıkan gereksinimler | 21-35 |
| 3. Ana kararlar | 37-61 |
| ↳ Proje yapısı | 53-61 |
| 4. Hedef bütçeler | 63-84 |
| 5. Ölü alan: nesne havuzu | 86-112 |
| 6. Optimizasyon teknikleri | 114-175 |
| ↳ Render | 118-138 |
| ↳ Fizik | 140-151 |
| ↳ Bellek ve CPU | 153-165 |
| ↳ Yükleme | 167-175 |
| 7. Parçalama tasarımı | 177-195 |
| 8. AI ajanları için tasarım | 197-345 |
| ↳ 8.1 API kuralları | 201-208 |
| ↳ 8.2 Ajanın kendi sistemi | 210-223 |
| ↳ 8.3 Geri bildirim döngüsü | 225-252 |
| ↳ 8.4 Ajan dokümanı | 254-268 |
| ↳ 8.5 Oyun içeriği ekleme | 270-317 |
| ↳ 8.6 İstenen görsel teknikler | 319-345 |
| 9. Devir dosyası: `yapılacakskill.md` | 347-353 |
| 10. Fazlar | 355-649 |
| ↳ Lisans (kullanıcı kararı, 2026-12-29) | 367-379 |
| ↳ Test dünyası (kullanıcı için) | 381-394 |
| ↳ Kullanıcı geri bildirimi, ilk oyun denemesi (2026-12-30) | 396-445 |
| ↳ F13 Keskin görüntü ve ayna yansıması (kullanıcı kararı, 2026-12-30) | 447-458 |
| ↳ F0 Kurulum ve ölçüm | 460-469 |
| ↳ F1 Çekirdek | 471-481 |
| ↳ F2 Temel render | 483-502 |
| ↳ F3 Varlık hattı | 504-515 |
| ↳ F4 Işık | 517-529 |
| ↳ F5 Fizik | 531-543 |
| ↳ F6 Karakter ve hikaye | 545-561 |
| ↳ F7 Araç ve uzun yol | 563-573 |
| ↳ F8 Parçalama | 575-583 |
| ↳ F9 Ses, kayıt, menü | 585-593 |
| ↳ F10 AI katmanı ve örnek oyun | 595-609 |
| ↳ F10b Dağıtım paketi: tek zip (kullanıcı kararı, 2026-12-30) | 611-624 |
| ↳ F10c Oyun yapma skill'i ve rehber (kullanıcı kararı, 2026-12-30; Neon istendi, kotası bitik: Astra yazar, Neon 4 Ocak sonrası gözden geçirir) | 626-634 |
| ↳ F11 Devir teslim | 636-640 |
| ↳ F12 Diğer motorlarla kıyaslama | 642-649 |
| 11. Riskler | 651-667 |
| 12. Araştırma kaynakları | 669-715 |
| ↳ Benzer oyunların mağaza gereksinimleri | 687-693 |
| ↳ Varlık kaynakları ve lisans (2026-12-29) | 695-708 |
| ↳ Araştırmada bulunamayanlar | 710-715 |
