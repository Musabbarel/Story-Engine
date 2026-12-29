# Anlık durum

- Aktif modlar: gece modu + geniş mod
- Proje alt-ajan limiti (`X`): 8
- Havuzdaki thread'ler: `a424fb4504b99ffac` (Haiku, boşta), `a137c10f409719c56` (Sonnet, F1 çekirdek)

## Konu

Kısa, hikayeli, low-poly birinci şahıs oyunlar için sıfırdan optimize motor. Yalnızca `breakable` işaretli nesneler kırılır.

## Durum

- Planlama sürüyor. Asıl kullanıcı AI ajanları; motor dokümanı onlara göre. Skill bu projede YAZILMAYACAK. `yapılacakskill.md` devir dosyası her faz sonunda güncellenir, kullanıcı başka projeye verir.
- Plan taslağı hazır: `yapılacaklar.md`, satır haritası `şema.md`.
- Seçimler: Rust + Vulkan, 427x240 iç çözünürlük, lightmap, kendi fiziğimiz, önceden kırılmış Voronoi parçaları. Voxel önerisi düştü.
- F0 GEÇTİ (2026-12-29). F1 iki kolda: Sonnet (havuz, arena, döngü, girdi), Carbon (sistem kaydı).
- Test dünyası plana eklendi: F5'te ilk oynanabilir sürüm, her faz köşe ekler.
- Rust ve Blender bu makinede bulunamadı.

- İçerik modeli eklendi (bölüm 8.5): yapı taşı, hazır kit (ateşli silah, yakın dövüş, araba, tekne), içerik, özel sistem.
- Kullanıcı kararı: ağır içerik riskini skill önler (az poligonlu varlık yapımı), `pack` denetimi ikinci kapıdır. `yapılacakskill.md`'ye eklendi.
- Kullanıcı daha önce motor yapmadı; sistemi sade dille anlat.

- Üçgen bütçesi kullanıcı itirazıyla 25.000'den geçici 100.000'e çıktı. Kesin sayı F2 stres ölçümünden gelecek.

## Sonraki adım

1. F1 teslimlerini ana ajan test etsin, sonra Neon havuz testi + temiz ajan testi.
2. F1 geçerse F2 (render) ve F5 (fizik) paralel.

## Gece modu notları

- Döngü: alt ajan teslim eder, ana ajan testleri kendisi çalıştırır, kabul geçerse commit + push, sonraki faz. Onay sorulmaz.
- `delegate_task` hedefleri: Neon = `antigravity` / `gemini-4-neon`, Carbon = `antigravity` / `gemini-4-carbon`, Astra = `codex` / `gpt-6.3-astra`. Sonnet ve Haiku: yerel `Agent`.
- Push: `https://github.com/Musabbarel/ai-angine.git`, `gh auth git-credential` ile. SSH `origin` host key hatası veriyor. Commit kimliği ortam değişkeniyle GitHub noreply adresi.
- İlk yedek: 24a6cef.
- Vulkan doğrulama katmanı `.tools/vvl` içinde (git dışı, Arch imzası doğrulandı). Kullanım: `VK_ADD_LAYER_PATH=$PWD/.tools/vvl/usr/share/vulkan/explicit_layer.d LD_LIBRARY_PATH=$PWD/.tools/vvl/usr/lib ./target/debug/angine bench --frames 120`
- Cargo PATH'te değil: `export PATH=$HOME/.cargo/bin:$PATH`
