# Yapılacaklar: kısa hikayeli retro oyun motoru

Durum: ONAYLI (2026-12-29, `execute`). F0 bitti. F1, F2a ve F6a bitti. F2c, F3a, F5a, F9 sürüyor.
"Hedef" yazan sayılar ölçüm değildir. F0 ve F2'de ölçülür, gerekirse düzeltilir.

## 1. Amaç

- Kısa, hikayeli, birinci şahıs, low-poly 3D oyunlar için sıfırdan motor.
- Motorun asıl kullanıcısı başka AI ajanlarıdır. API, hata mesajı, araç ve doküman onlara göre tasarlanır.
- Ajanın motor üstüne yazdığı kendi sistemleri de optimize olmalı. Motor bunu ölçer, doküman nasıl yapılacağını öğretir.
- Çıktı: motor (dokümanıyla), oyun yapma skill'i (`skill/`, F10c) ve `yapılacakskill.md` devir dosyası.
- Öncelik sırası: optimizasyon, takılmasız akış, görsel tarz, geliştirme kolaylığı.

### Kapsam dışı

- Açık dünya, çok oyunculu, voxel dünya, her şeyin kırılması.
- Işın izleme, tam PBR, ekran uzayı AO (SSAO), hacimsel ışık, çalışırken displacement/tessellation, TAA, gerçek zamanlı küresel aydınlatma.
- Kendi görsel editörümüz. Sahne Blender'da veya veri dosyasında kurulur.
- Mobil, konsol, web.

## 2. Referans görsellerden çıkan gereksinimler

| Görselde olan | Motorda karşılığı |
|---|---|
| Piksel blokları yaklaşık 3 px, altyazı keskin | 3D düşük çözünürlükte (hedef 427x240), arayüz tam çözünürlükte |
| Gece, turuncu sokak lambası, yanan pencereler | Pişirilmiş (baked) ışık, emissive doku |
| Kibrit ve sigara ışığı elleri aydınlatıyor | Az sayıda küçük dinamik ışık |
| Araba ve lamba direği gölgesi | Statik gölge lightmap'te, hareketli nesneye tek gölge haritası |
| Eller, sigara paketi, pasaport | Ayrı FOV'lu el katmanı, kemik animasyonu, eşya durum makinesi |
| Nöbetçi, yayalar | Skinned karakter, basit yol takibi, konuşma pozu |
| Kokpit, direksiyon, hız göstergesi | Işın tabanlı araç fiziği, göstergeye bağlı kemik/ibre |
| Uzun cadde, arabayı dışarıdan gösterme | Bölge akışı, tekrar kullanılan yol parçaları, kamera geçişi |
| Sis, uzak dağ, duman, kar | Mesafe sisi, gökyüzü kubbesi, parçacık havuzu |
| Çıplak ağaç ve çalı | Alpha-test kart, instancing |
| "Purpose of visit?" altyazısı | Diyalog, altyazı, yerelleştirme, bayraklar |

## 3. Ana kararlar

| Konu | Karar | Neden | Elenen |
|---|---|---|---|
| Dil | Rust | GC yok, veri yarışlarının çoğunu derleyici yakalar | C++ (AI kodunda bellek hatası riski), C# (GC) |
| Grafik API | Vulkan 1.3, `ash` | Pipeline ve bellek denetimi bizde | OpenGL (sürücü derleme zamanı belirsiz), wgpu (ek katman) |
| Çizim | Forward, tek geçiş, CPU culling + instancing | Sahne küçük, dahili GPU'da bant genişliği değerli | Deferred, GPU-driven (bu ölçekte gereksiz) |
| Işık | Lightmap + probe + nesne başına en fazla 4 dinamik ışık | Gece sahnelerinin ışığı çoğunlukla sabit | Tüm lambalar gerçek zamanlı |
| Fizik | Kendi küçük motorumuz | İstek bu; ihtiyaç dar | Hazır motor. Rapier yalnızca testte karşılaştırma için |
| Parçalama | Önceden kırılmış dışbükey Voronoi parçaları | Çalışırken kesme hesabı yok, yalnızca işaretli nesne öder | Voxel, çalışırken kesme |
| Oyun kodu | Rust + RON veri dosyaları | Script yorumlayıcısı ve GC maliyeti yok | Lua |
| Sahne | glTF, Blender özel alanları | Editör yazmaya gerek kalmaz | Kendi editörümüz |
| İş parçacığı | Ana thread + yükleyici + ses | Hareket az; ölçüm gerektirirse job system eklenir | Baştan karmaşık job system |

Dış kütüphane yalnızca: pencere (`winit`), Vulkan bağlama (`ash`), matematik (`glam`), ses aygıtı (`cpal`), dosya çözme (`gltf`, `png`, `ron`, `serde`, ses codec'i). Motor mantığı bizim.

### Proje yapısı

- `engine/`: modüller `core`, `render`, `physics`, `fracture`, `audio`, `story`
- `pack/`: varlık paketleyici, lightmap pişirici, kırma aracı. Oyuncuya gitmez.
- `game/`: örnek oyun
- `cli/`: ajanın kullandığı tek komut, `story-engine`
- `AGENTS.md`, `docs/ai/`: ajan dokümanı
- `yapılacakskill.md`: başka projede skill yazacak ajana devir dosyası
- `bench/`: sabit test sahneleri

## 4. Hedef bütçeler

Hedef makine: i7-1165G7 (4 çekirdek, 8 thread), Iris Xe, 15 GB RAM. Çıkış 1280x720 ve 1920x1080.

| Kalem | Hedef |
|---|---|
| Kare | 60 FPS kilitli, 16,67 ms |
| CPU toplam | ≤ 4 ms |
| GPU toplam | ≤ 5 ms |
| En kötü 1% kare | ≤ 16,67 ms |
| Fizik | ≤ 1 ms |
| Oyun + hikaye kodu | ≤ 1 ms |
| Kare içi heap ayırma | 0 |
| Oyun sırasında pipeline oluşturma | 0 |
| Toplam RAM | ≤ 512 MB |
| GPU belleği | ≤ 256 MB |
| Açılıştan menüye | ≤ 2 s |
| Görünen üçgen | ≤ 100.000 (F2a ölçümüyle sabitlendi). Intel'in 1:4 üçgen/piksel önerisi (K1) 25.000 verir, öneridir, kesin sınır değildir |
| Çizim çağrısı | ≤ 500 |
| Dinamik ışık / gölge veren | 16 / 1 |
| Uyanık rigid body | ≤ 128 |
| Skinned karakter | ≤ 12 görünür, ≤ 48 kemik |

## 5. Ölü alan: nesne havuzu

Fikir doğru. Teknik adı object pool. Tek düzeltme: kullanılmış mermi haritada uzak bir yere taşınmaz. Taşınsa fizik ve çizim onu işlemeye devam eder. Bunun yerine bellekte "boş" işaretlenir ve hiçbir döngüye girmez.

```
Bölüm yüklenirken: [boş][boş][boş][boş] ... tüm yer bir kez ayrılır
Ateş:              boş listeden numara al, konum ve hız yaz
Çarpma / süre sonu: numarayı boş listeye geri koy
Sonraki ateş:      aynı yer yeniden kullanılır
```

- Alma ve bırakma O(1). Kare içinde bellek ayırma yok.
- Aktif nesneler dizide yan yana durur; yalnızca onlar gezilir. Silinen yere sondaki taşınır.
- Kimlik = numara + nesil. Eski mermiye tutunan kod, yeni mermiyi yanlışlıkla değiştiremez.
- Alırken tüm alanlar sıfırlanır. Eski hız veya hasar kalmaz.
- Mermi rigid body değildir. Her adımda önceki ve yeni konum arasına ışın atılır; hızlı mermi duvardan geçmez.

| Havuz | Kapasite (hedef) | Dolunca |
|---|---|---|
| Mermi | 256 | En eskiyi geri al |
| Boş kovan | 64 | En eskiyi geri al |
| Kırık parça | 512 | Uyuyan en eskiyi geri al |
| Parçacık | 4096 | Yeni parçacığı atla |
| İz (decal) | 256 | En eskiyi geri al |
| Ses kanalı | 32 | En düşük öncelikliyi kes |
| Yol / çevre parçası | 32 | Arkada kalanı öne al |
| NPC | 16 | Oluşturma reddedilir, log yazılır |

## 6. Optimizasyon teknikleri

Öncelik: A = ilk sürümde şart, B = ilk sürümde var, C = yalnızca ölçüm gerektirirse.

### Render

| # | Teknik | Ne kazandırır | Öncelik |
|---|---|---|---|
| R1 | 427x240 iç çözünürlük, nearest büyütme | 1080p'ye göre yaklaşık 20 kat az piksel (102.480 / 2.073.600) | A |
| R2 | Lightmap | Sabit lambanın çalışma maliyeti doku okumaya iner | A |
| R3 | Işık probe'ları | Hareketli nesne de pişmiş ışıktan yararlanır | A |
| R4 | Tüm pipeline'ları yüklemede oluşturma + diskte cache | Shader takılması olmaz | A |
| R5 | Frustum culling | Kamera dışı çizilmez | A |
| R6 | Bölge / portal culling | Duvar arkasındaki oda çizilmez | B |
| R7 | Instancing | Aynı ağaç, pencere, direk tek çağrıda | A |
| R8 | Statik geometriyi bölge başına birleştirme | Az çizim çağrısı | A |
| R9 | Texture array + malzeme sıralama | Az durum değişimi | A |
| R10 | BC sıkıştırma + mipmap | Az bellek ve bant genişliği (K6). Arayüz ve yazı dokusu sıkıştırılmaz | A |
| R11 | Opak nesneyi önden arkaya çizme | Üst üste boyama azalır | A |
| R12 | Mesafeye göre 2 LOD + sisle kesme | Uzak üçgen azalır | B |
| R13 | Statik ışık gölgesini lightmap'e gömme | Her kare gölge haritası çizilmez | A |
| R14 | Tek dinamik gölge haritası, uzakta blob gölge | Gölge maliyeti sabit kalır | B |
| R15 | Renk azaltma, dither, büyütme tek geçişte | Tam ekran geçiş sayısı düşer | A |
| R16 | Sıkıştırılmış vertex (16 bit konum, oct normal) | Az vertex belleği | B |
| R17 | GPU-driven culling, clustered ışık | 500 çağrı bütçesi aşılırsa | C |

### Fizik

| # | Teknik | Ne kazandırır | Öncelik |
|---|---|---|---|
| P1 | 60 Hz sabit adım, çizimde ara değer | Kararlı fizik. Kare başına en fazla 4 adım | A |
| P2 | Uyku | Duran nesne neredeyse bedava | A |
| P3 | Statik dünya için önceden kurulmuş BVH | Hızlı ışın ve çarpışma sorgusu | A |
| P4 | Dinamikler için sweep-and-prune | Gereksiz çift testi yok | A |
| P5 | Basit çarpışma şekli | Kutu, küre, kapsül, ≤ 32 köşeli hull | A |
| P6 | Çarpışma katmanı maskesi | Parça-parça çarpışması kapatılabilir | A |
| P7 | Yalnızca hızlı nesnede CCD | Tünelleme maliyetsiz önlenir | A |
| P8 | SIMD çözücü | Uyanık cisim bütçesi aşılırsa | C |

### Bellek ve CPU

| # | Teknik | Ne kazandırır | Öncelik |
|---|---|---|---|
| M1 | Nesne havuzu (bölüm 5) | Oluşturma/silme takılması yok | A |
| M2 | Kare arenası | Geçici veri kare sonunda topluca silinir | A |
| M3 | Bölge arenası | Bölge kapanınca tek işlemde boşalır | A |
| M4 | Sıcak veriyi dizilerde tutma (SoA) | Cache ıskası azalır | A |
| M5 | Nesilli kimlik | Pointer takibi ve sarkan referans yok | A |
| M6 | String yerine derlenmiş kimlik | Karede metin karşılaştırma yok | A |
| M7 | Olay tabanlı oyun kodu | Tetikleyici beklerken kod çalışmaz | A |
| M8 | Uzak NPC'yi 10 Hz güncelleme | Animasyon ve AI maliyeti düşer | B |
| M9 | Kare sınırlama, menüde ve arka planda düşük FPS | Isı ve pil | A |

### Yükleme

| # | Teknik | Ne kazandırır | Öncelik |
|---|---|---|---|
| L1 | İkili paket, GPU'ya hazır biçim | Açılışta PNG/glTF çözme yok | A |
| L2 | Yükleyici thread + kare başına yükleme sınırı | Bölge geçişinde takılma yok | A |
| L3 | Sonraki bölgeyi hikaye tetikleyicisiyle önden yükleme | Yükleme ekranı gizlenir | B |
| L4 | Yol parçalarını döndürme, arabayı orijine yakın tutma | Uzun yol az bellekle, titremesiz | B |
| L5 | Müzik ve seslendirmeyi akıtma, kısa efekti bellekte tutma | RAM düşer | A |

## 7. Parçalama tasarımı

1. Yapımcı Blender'da nesneye `breakable=true` yazar. Yazmadığı nesne kırılmaz ve ek maliyeti yoktur.
2. `pack` nesneyi 8-32 dışbükey parçaya böler. Parça mesh'i, hull, kütle ve komşuluk maskesi (`u32`) pakete girer.
3. Nesne kırılana kadar tek mesh ve tek çarpışma şeklidir.
4. Darbe eşiği aşılınca bütün mesh gizlenir, parçalar görünür.
5. Darbe yarıçapındaki parçalar koparılır. Kalanlar için sabit noktaya bağlılık bit maskesiyle taranır; bağlantısı kalmayan parça düşer.
6. Kopan parça havuzdan rigid body alır. Yarıçapı 3 cm altındaki parça yalnızca parçacıktır.
7. Parça uyuyunca fizikten çıkar. Ekran dışındayken veya havuz dolunca geri alınır.

| Malzeme | Kırılma |
|---|---|
| Cam | Darbe merkezli ışınsal desen, 24 parça, düşük eşik |
| Ahşap | Lif yönünde uzun parçalar, 12 parça |
| Beton / tuğla | Düzgün Voronoi, 24 parça, toz parçacığı |
| Seramik | Düzgün Voronoi, 16 parça, ilk darbede tamamı |

Alanlar: `breakable`, `break_material`, `break_threshold`, `break_pieces`, `break_anchor`, `break_event` (hikaye bayrağı tetikler).
Sınır: Tek kırılmada en fazla 32 parça. Kesme çizgisi vurulan noktaya göre çalışırken yeniden hesaplanmaz.

## 8. AI ajanları için tasarım

Varsayım: Ajan motoru ilk kez görüyor, ekranı izleyemiyor, bağlamı sınırlı ve hatayı yalnızca metinden anlıyor.

### 8.1 API kuralları

- Bir iş için tek yol. Kolay yol aynı zamanda hızlı yoldur.
- Dar API: `spawn`, `raycast`, `play`, `say`, `set_flag`, `on_trigger`, `on_interact`.
- `spawn` her zaman havuzdan alır. Havuzsuz oluşturma yolu yoktur.
- Ham GPU nesnesi ve sınırsız kaynak dışarı açılmaz.
- Birimler tipte görünür: metre, saniye, radyan. Yanlış birim derlenmez.
- Geçersiz kimlik çökertmez; `None` döner ve geliştirme modunda log yazar.

### 8.2 Ajanın kendi sistemi

Ajan yeni sistem eklerken şunları bildirmek zorundadır. Eksikse derlenmez.

| Alan | Örnek | Neden |
|---|---|---|
| `budget_us` | 200 | Aşarsa sistem adıyla raporlanır |
| `rate` | `Event`, `Hz(10)`, `EveryFrame` | Her kare çalışmak bilinçli seçim olur |
| `capacity` | 64 | Bellek yüklemede ayrılır |
| `when_full` | `RecycleOldest` | Dolma davranışı belirsiz kalmaz |

- `story-engine new system <ad>` bu alanlarla, testiyle ve bench sahnesiyle şablon üretir.
- Ajanın karar sırası: olay yeterli mi, 10 Hz yeterli mi, yakındakiler yeterli mi, gerçekten her kare mi?
- Bütçe değişikliği `budgets.ron` içinde yapılır. `story-engine check` varsayılandan sapmaları her raporda listeler; ajan sınırı sessizce yükseltemez.

### 8.3 Geri bildirim döngüsü

```
yaz ► story-engine check ► story-engine run --headless ► story-engine bench ► raporu oku ► düzelt
```

| Komut | Çıktı |
|---|---|
| `story-engine new scene/system/prop <ad>` | Çalışan şablon |
| `story-engine check` | Varlık, veri, bütçe, eksik referans hataları |
| `story-engine run --headless --input kayit.ron --frames 600` | Durum JSON'u, istenen karelerin PNG'si |
| `story-engine bench` | Sistem başına süre, çizim, üçgen, ayırma, önceki sonuçla fark |
| `story-engine explain <kod>` | Hatanın nedeni ve düzeltilmiş örnek |

- Tüm komutlarda `--json`. Başarısızlıkta çıkış kodu 1.
- Aynı girdi kaydı aynı makinede aynı oyun durumunu üretir.
- Gerileme kapısı: ortalama veya en kötü %1 kare %5'ten fazla kötüleşirse çıkış kodu 1.
- Hata biçimi sabittir:

```
E0142 texture_too_large  assets/car.png
  ölçülen: 2048x2048   sınır: 256x256
  düzelt: 256x256'ya küçült veya detail_texture=true yaz (sınır 512x512)
  bilgi: docs/ai/textures.md
```

- Varsayılan doku sınırı 256x256; el ve okunacak belge için 512x512.
- Kare içi heap ayırma geliştirme modunda hata verir ve çağıran satırı gösterir.

### 8.4 Ajan dokümanı

| Dosya | İçerik | Nasıl güncel kalır |
|---|---|---|
| `AGENTS.md` | Giriş: komutlar, 10 kural, hangi iş için hangi dosya. En fazla 150 satır | Elle, satır sınırı testli |
| `docs/ai/api.md` | Her fonksiyon: ne yapar, maliyeti, sınırı, örneği | Koddan üretilir |
| `docs/ai/costs.md` | İşlem başına ölçülen süre ve bütçedeki payı | `bench` sonucundan üretilir |
| `docs/ai/systems.md` | Kendi sistemini optimize yazma, yanlış/doğru örnek çiftleri | Örnekler derlenir ve ölçülür |
| `docs/ai/recipes/` | Kapı, diyalog, araba, mermi, kırılan cam, bölge geçişi | Her tarif CI'da çalışır |
| `docs/ai/errors.md` | Hata kodları | Koddan üretilir |

- Dil: İngilizce. Farklı ajanlar kullanacağı için; bu benim seçimim.
- Her sayfa tek başına anlaşılır ve en fazla 300 satırdır. Ajan yalnızca ihtiyacını okur.
- Ölçülmemiş performans iddiası yazılmaz.
- Doküman en sona bırakılmaz. Her faz kendi sayfasını ve çalışan tarifini teslim eder.

### 8.5 Oyun içeriği ekleme

Motor "kılıç" veya "tekne" kavramını bilmez. Genel yapı taşı verir; oyun bunları birleştirir.

| Katman | Kim yazar | Örnek |
|---|---|---|
| 1. Yapı taşı | Motor | ışın, şekil süpürme, kuvvet, eklem, animasyon, havuz, ses, olay, hasar |
| 2. Hazır kit | Motorla gelir, isteğe bağlı | ateşli silah, yakın dövüş, tekerlekli araç, tekne |
| 3. İçerik | Oyunu yapan ajan | model, animasyon, RON ayarı, sahne |
| 4. Özel sistem | Oyunu yapan ajan, gerekiyorsa | olta, kanca, uçak |

- Ajan 3. katmanla başlar. Yetmezse 4. katmanı bölüm 8.2 kurallarıyla `game/` içinde yazar. `engine/` değiştirilmez.
- Kullanılmayan kit derlemeye girmez, çalışma maliyeti yoktur.

#### Oyun klasörü

```
game/assets/characters/  items/  vehicles/  props/  audio/   glTF, PNG, ses
game/data/items/  vehicles/  characters/  dialogue/  scenes/ RON
game/src/systems/                                            özel Rust sistemleri
```

#### Karakter ve animasyon

1. Karakter glTF olarak gelir: mesh, doku, iskelet, klipler. En fazla 48 kemik.
2. İnsan karakterler ortak `humanoid` iskeletini kullanır. Bir yürüme klibi tüm insanlarda çalışır.
3. `characters/*.ron` klipleri eyleme bağlar: `idle`, `walk`, `talk`, `hit`.
4. Animasyon olayı veridir: `(time: 0.18, event: "hit_start")`. Vuruş, adım sesi ve kovan atma buradan tetiklenir.
5. Bağlama noktası (`hand_r`, `hip`, `head`) eşyayı kemiğe takar.
6. `story-engine preview <karakter> --clip walk` ekransız kareleri PNG yapar; ajan sonucu görür.
7. İnsan dışı iskelet serbesttir, kendi klibini getirir. İskeletler arası animasyon çevirme ilk sürümde yoktur.

Animasyon kaynağı: Blender'da elle, Blender script'iyle, lisansı uygun hazır klip veya basit prosedürel hareket. Motor animasyon üretmez.

#### Eşya ve silah

- Ortak eşya: model, bağlama noktası, el klipleri, ses, `use` eylemi.
- `use` türleri: `Shoot`, `Melee`, `Consume`, `Inspect`, `Event`.
- `Shoot`: anlık ışın veya havuzdan mermi; tepme, şarjör, iz, kovan.
- `Melee`: `hit_start` ile `hit_end` arasında kılıcın önceki ve yeni konumu arası taranır. Bir savuruş aynı hedefe bir kez vurur.
- İkisi de aynı `Damage` olayını üretir. NPC, sandık ve cam silah türünü bilmez.

#### Araç

- Ortak kısım: koltuk, binme/inme, kamera, girdi (`throttle`, `steer`, `brake`), motor sesi, gösterge.
- Değişen kısım hareket modelidir: `Wheeled` (süspansiyon ışını), `Boat` (4-8 kaldırma noktası, su direnci, pervane kuvveti).
- Su yüksekliği tek fonksiyondur; fizik ve görüntü aynı dalgayı kullanır.
- Yeni model (uçak gibi) `VehicleModel` arayüzüyle `game/` içinde yazılır; koltuk, kamera ve girdi yeniden kullanılır.

### 8.6 İstenen görsel teknikler

Oyun sahibi ajana teknik adı verir ("bloom, PBR, AO kullan"). Ajan her adın bu motordaki karşılığını `docs/ai/techniques.md` içinde bulur.

| İstenen | Motordaki karşılığı | Durum |
|---|---|---|
| Blender | glTF hattı | Var |
| Shadow map | Sabit ışık lightmap'te, 1 canlı gölge haritası | Var |
| Particle system | 4096'lık havuz | Var |
| Instanced foliage | Instancing + vertex shader'da rüzgar | Var, rüzgar eklendi |
| World dressing | Instancing + `pack` içinde tohumlu serpiştirme | Var, serpiştirme eklendi |
| Ambient occlusion | Lightmap'e pişirilir. Hareketli nesnede blob gölge | Karşılık |
| Displacement | `pack` geometriye veya normal map'e çevirir | Karşılık |
| Procedural architecture | Blender script'i veya `pack` üreteci; sonuç sabit mesh | Karşılık |
| Normal map | Malzeme seçeneği. Lightmap için baskın ışık yönü saklanır | Eklendi |
| PBR materials | Sade metal/roughness + bölge başına 1 sabit yansıma haritası | Eklendi, sade |
| Atmospheric scattering | Önceden hesaplanan gökyüzü dokusu | Eklendi |
| Aerial perspective | Sis rengi gökyüzü yönünden alınır | Eklendi |
| Bloom | Düşük çözünürlükte küçült/büyüt | Eklendi |
| Color grading | Son geçişte LUT dokusu, ek geçiş yok | Eklendi |
| Flow map | Su ve malzemede akış dokusu | Eklendi |
| Signed distance field | Yazı ve ikon; oyun shader'ında küçük şekil. Tüm sahne SDF çizimi yok | Kısmi |

- Her seçenek malzeme veya sahne başına açılır. Kapalı seçeneğin GPU maliyeti yoktur.
- Özel shader: ajan `game/shaders/` içine malzeme fonksiyonu yazar. `pack` derler, pipeline yüklemede oluşur, GPU süresi malzeme adıyla raporlanır. Doku okuma sayısı ve döngü sınırlıdır.
- Ajan desteklenmeyen tekniği sessizce atlamaz ve taklit edip "yaptım" demez. Kullanıcıya karşılığını ve farkını yazar.
- `techniques.md` her satırda ölçülen GPU maliyetini verir.

## 9. Devir dosyası: `yapılacakskill.md`

- Kullanıcı kararı değişti (2026-12-30 gece): oyun yapma skill'i bu projede yazılır (F10c, Neon). Bu dosya o skill'in kaynak notudur.
- Dosya iki şeyi öğretir: motorun kullanımı, skill'in yazımı ve sınanması.
- Tek başına anlaşılır olmalıdır. Bu sohbete veya `yapılacaklar.md` dosyasına başvurmaz.
- Yalnızca ana ajan yazar. Alt ajanlar öğrendikleri dersi raporlarında bildirir.
- Her faz sonunda güncellenir: `[PLAN]` etiketleri `[VAR]` veya `[ÖLÇÜLDÜ]` olur, bölüm 8'e yaşanan dersler eklenir.

## 10. Fazlar

Her fazın sonunda ana ajan testi çalıştırır. Kabul ölçütü geçmeden ona bağlı faz başlamaz. Bağımlılık `şema.md` içindedir.
Toplam havuz 10 alt ajan, aynı anda en fazla 5.

F1'den itibaren her fazın ortak teslimi:

- [ ] Fazın `docs/ai/` sayfası ve CI'da çalışan en az bir tarif. (Sonnet)
- [ ] Yeni hata kodları ve `story-engine explain` metinleri. (Sonnet)
- [ ] `yapılacakskill.md` güncellemesi. (Ana ajan)
- [ ] Ajan testi: motoru tanımayan temiz bağlamlı ajan, yalnızca dokümanla fazın özelliğini kullanır. Takıldığı yer API veya doküman hatası sayılır. (Neon)

### Lisans (kullanıcı kararı, 2026-12-29)

- Motorla yapılan oyun satılabilir ve kapalı kaynak kalabilir. Motor için ücret veya pay istenmez.
- Oyunda motorun yapımcısı yazılır, açılışta motorun adı gösterilir.
- Motoru değiştiren veya geliştiren, bununla oyun dağıtırsa motor kısmını aynı lisansla açık yayınlar. Örnek: ışın izleme ekleyen motor kodunu açar, oyununu açmaz.
- [x] Mevcut lisans metinlerini doğrula. (Haiku)
- [x] Lisans metni: kullanıcı yazdı (Story Engine License 1.0, `LICENSE` + `LISANS-OZETI.md`), 2026-12-30'da eklendi, depo aynı gün herkese açıldı. Hukukçu kontrolü yapılmadı. Örnek içerik istisnası (CC0) aynı gün kullanıcı onayıyla eklendi.
- [ ] Lisans madde 4: "Made with Story Engine" yazısı oyun sonunda ve yapımcılar bölümünde gösterilir (açılış şartı kalktı). Hazır bitiş ekranı ve "Yapımcılar" satırı motorla gelir; `story-engine check` eksikse uyarır. (Sonnet)
- [ ] Bağımlılık lisans listesi oyun paketine otomatik eklenir. (Sonnet)

- Erteleme (kullanıcı): yapımcı adı, logo ve yeni motor adı motor bitince belirlenecek. "story-engine" geçici addır; adlar tek yerde toplanıp F10'da değiştirilecek.
- Metin araştırması: MPL-2.0 oyunu kapalı bırakır ama yeni motor dosyasını açtırmaz (1.10). CPAL-1.0 açılışta ad göstermeyi şart koşabilir (14) ama aynı dosya boşluğu var (1.9B). MPL 10.3 adı değiştirilmiş türev lisansa izin verir.
- Yön: MPL-2.0'dan yeniden adlandırılmış özel lisans + "motora eklenen yeni dosya da motordur" maddesi + CPAL benzeri açılış gösterimi. Hukukçu kontrolü şart.

### Test dünyası (kullanıcı için)

Düz zeminli tek sahne: `game/data/scenes/test_dunyasi.ron`. Kullanıcı hareketi ve etkileşimi burada elle dener. Biten her faz kendi köşesini ekler.

- [x] F5: yürüme, basamak, rampa, kutular, kapı, mermi hedefi. İlk oynanabilir sürüm. (Sonnet)
- [x] F6: eşya masası, silah ve kılıç standı, konuşan NPC. (Sonnet)
- [x] F7: araba pisti, tekne havuzu. (Sonnet)
- [~] F8: kırılabilir cam, sandık, duvar. (Sonnet)
- [~] F9: ses alanı, kayıt noktası. (Sonnet)
- [x] Ekranda FPS, sistem süreleri; tuşla sahneyi sıfırlama. (Sonnet)
- [x] `story-engine run --scene ...`: pencerede dönen kamera, özellikleri tuşla açıp kapatma. Kullanıcı 3B testleri izlemek istiyor; her 3B iş pencerede de gösterilir. (Opus)
- Simülasyon ve varlıklar (2026-12-29): ekransız GEÇTİ; 12 oyun testi, adım ortalama 0,072 ms, %1 0,27 ms (yük 14), ayırma 0. Kalan: çizime ve pencereye bağlama (F2d sonrası), sesleri dinleme. Kayıt şimdilik girdiyi yeniden oynatır (en çok 30 dakika).
- Oynanabilir sürüm (2026-12-30): `cargo run --release -p story-engine-game`. 456 test GEÇTİ. 68 s yürüyüş, yük 26: GPU %1 720p 3,6-3,7 ms, 1080p 4,2 ms; kare %1 18,6-21,6 ms (sınır 16,67: yük altında TUTMUYOR, boş makinede ölçülecek). Kalan: gerçek pencerede deneme (fare, ses, gamepad), saydam cam.
- Kabul: kullanıcı tek komutla açar, tuş listesi ekranda görünür.

### Kullanıcı geri bildirimi, ilk oyun denemesi (2026-12-30)

Kullanıcı test dünyasını 7 dakika oynadı: "gayet güzel olmuş, birkaç ince ayar lazım". Buradaki her şey motorla birlikte gider (kullanıcı kararı).

- [x] Bağımsız testin bulduğu 8 hata düzeltildi (2026-12-30, Opus): avlu sınırı, düşen eşya, bırakılan kılıç ve tabanca, sandıkla zorlanan kapı, uzaklaşınca kapanan konuşma, duraklatmada takılan kayıt oynatma. Temiz kopyada 477 test + `play_stress` 25 test GEÇTİ (10 dakikalık `interrupt_walk` ajanda geçti).
- Kullanıcının kendi kaydı yeni sürümde baştan sona oynatıldı (12.974 kare, yük 15): GPU %1 3,7 ms, en kötü 4,6 ms; kare %1 24,5 ms; adım ortalama 0,17, %1 1,11, en kötü 14,7 ms; bir karede işlemci işi 175 ms. Ekran kartı sebep değil; düşüş işlemci tarafında. 354 ayırma (en çok 126, kayıt anı).

G1 Hareket (Sonnet; `engine/src/physics/character.rs`, `engine/src/core/input.rs`, `game/`):

- [x] Zıplama ince ayarı. Ölçülen sebep: `jump_speed` 5,0 ve `gravity` 9,81 ile 1,27 m yükseklik, 1,02 s havada kalma; süzülme hissi verir. Hedef: 0,9-1,0 m yükseklik, 0,60-0,70 s havada kalma. Yükselme ve düşme yerçekimi ayrı ayar; tuş erken bırakılınca alçak zıplama; kenardan düştükten sonra 0,1 s içinde zıplayabilme; yere değmeden 0,1 s önce basılan zıplamayı kabul; inişte küçük kamera çökmesi (kapatılabilir). Hepsi `CharacterConfig` alanı, 60 Hz adımda ve kayıtta (save) aynı.
- [x] Çömelme varsayılan sistemde. Motorda var (`crouch_height` 1,0 m, `crouch_speed` 2,25 m/s, başın üstü doluysa kalkmaz), oyun `crouch: false` veriyor. Yap: `crouch` eylemi (Sol Ctrl + C, gamepad East), basılı tut veya aç/kapa ayarı, göz yüksekliği yumuşak geçiş (0,15 s), sessiz adım, ekrandaki tuş listesi. Test dünyasına altından çömelerek geçilen engel.
- [x] Fare tekerleğiyle eşya değiştirme. Girdi katmanında tekerlek olayı yok: `RawEvent` ve RON eylemi olarak ekle (yukarı/aşağı ayrı), kayıt ve oynatmaya gir. Boş yuvaları atla, uçta başa dön, diyalog seçenekleri açıkken seçim değiştirsin, silah değiştirme süresini bozmasın.

G2 Kare hızı (Sonnet; ölçüm overseer):

- [x] Ayarlar menüsüne kare sınırı: 60 (varsayılan) ve 30. Bugün `Pacer` 60'ta sabit; ekran 60 Hz olduğundan yalnızca tam bölenler (60, 30) düzgün akar, 50 veya 45 titreme yapar. Fizik adımı 60 Hz kalır, 30 karede ara değerleme (`alpha`) kullanılır.
- [x] Ani düşüşün sebebini bul: boş makinede `kullanici-0139.rec` ile kırma, ateş, parçacık ve kayıt anlarında adım, CPU ve GPU sürelerini ayır. Kullanıcı denerken 3 ajan derleme yapıyordu (8 çekirdekte yük 20), yani düşüşün ne kadarı oyundan bilinmiyor. 16,67 ms'yi aşan her iş için: kareye bölme, üst sınır veya ucuzlatma.
- [~] Kabul: boş makinede kırma ve patlama dahil kare %1 ≤ 16,67 ms; sınır 30 iken hiçbir kare 33,3 ms'yi geçmez.
- G1 + G2 sonucu (2026-12-30, Sonnet): temiz kopyada 517 test + `play_stress` 25 + `tour` GEÇTİ. Zıplama 0,93 m / 0,65 s, kısa basış yaklaşık 0,3 m; çıkılabilen en yüksek kenar 1,54 m yerine 1,24 m. Gamepad'de eşya bırakma East yerine DPadDown. Kullanıcı kaydı 3 kez oynatıldı: hepsinde yavaş olan adım yok, eski 14,7-21 ms adımlar makine yükü. Kalan: gerçek pencerede tekerlek, 30 FPS, gamepad; patlamalı ölçüm.

G3 Patlayıcı sistemi (tasarım ve çekirdek Opus veya Carbon, oyuna bağlama Sonnet; `engine/src/combat/explosion.rs`, `docs/ai/explosives.md`, `engine/examples/explosives.rs`):

- [x] Veri: `game/data/explosives/*.ron`: iç ve dış yarıçap, hasar, itme, azalma eğrisi, fitil süresi, tetik (süre, çarpma, hasar alma, hikaye olayı), parçacık, ses, ışık parlaması, kamera sarsıntısı. Hatalı alan kodlu hata verir, `story-engine check` denetler.
- [x] Motor tarafı (2026-12-30, Opus): commit edildi, 497 test GEÇTİ. 8 bomba + 128 uyanık cisim + 8 kırılan panel aynı adımda, yük 3: patlama ortalama 1,30, %1 2,12, en kötü 3,30 ms; fizik ve kırılma dahil en kötü 4,3 ms; ayırma 0. Eksik: durağan pencere camı duvar gibi korur; aynı adımdaki ikinci patlama yeni kopan parçayı itmez. Bağımsız test ve oyuna bağlama bitti.
- [x] Etki: yarıçaptaki hedefler sabit kapasiteli sorguyla bulunur; duvar arkası ışınla kontrol edilir ve korunur; aynı `Damage` olayı üretilir (NPC, sandık, cam patlayıcıyı ayrıca bilmez); cisimler ve oyuncu itilir; kırılabilir nesne F8 yolundan kırılır, parçalar merkezden dışa savrulur.
- [x] Zincirleme: patlayan varil yanındakini patlatır; adım başına üst sınır, kalanı sonraki adıma kalır. Sıra belirlidir, kayıt ve oynatma bit düzeyinde aynı.
- [x] Test dünyası: atılabilen el bombası (basılı tut, bırakınca at, yerde seker) ve vurulunca patlayan varil; yanında cam, sandık, tuğla duvar.
- [x] Bağımsız test (Astra, 2026-12-30): 5 hata, `engine/tests/explosives_stress.rs`; 36.000 adım belirlenimci, ayırma 0. Dördü düzeltildi; beşincisi (denge değeri) hata değil, karar. Karar: denge değeri değişince eski kayıt geçerli kalır. Kapsam: aynı adımda 8 patlama, duvar arkası, sıfır mesafe, dolu havuz, patlarken kayıt.
- [~] Kabul: 8 patlama aynı adımda, adım başına ayırma 0, süre ölçülür ve yazılır; kare %1 ≤ 16,67 ms. Oyunda 3 bomba + 4 varil, yük 18-20: adım ortalama 0,25-0,40, GPU %1 3,8 ms, kare %1 23,5-27,7 ms, ayırma 0. Kare %1 boş makinede yeniden ölçülecek.
- G3 + G4 sonucu (2026-12-30): temiz kopyada 530 test + `play_stress` 25 + `tour` GEÇTİ. Kayıt düzeni değişti, eski oyun kayıtları açılmaz. Kalan: pencerede deneme, parlama şiddeti (en parlak anda fazla), NPC'nin patlamaya tepkisi, taşınan varilin patlaması, patlamayla tuğla kırma testi.

G4 FPV kolları (varlık Astra, bağlama Sonnet; `pack/examples/test_assets.rs`, `game/assets/hands.glb`, `game/data/characters/hands.ron`):

- [x] Birinci şahıs iskeletinde kol başına yalnızca `lower_arm` ve `hand` kemiği var; dirsek ve üst kol yok, bu yüzden boru gibi görünüyor. `person.glb` iskeletinde `upper_arm` + `lower_arm` + `hand` var, dirsek bükülüyor. Yap: FPV'ye `upper_arm_l/r` ekle, dirsekte ve bilekte yumuşak ağırlık, bilek incelmesi, kol kıvrımı, avuç + başparmak + birleşik dört parmak (2 eklem). `humanoid` kemik adlarıyla aynı kalsın.
- [x] Klipler: tabanca tutma, şarjör değiştirme, kılıç savurma, fincan, bomba atma, boş el; dirsek her klipte bükülsün, kol ekran kenarından kopuk görünmesin. 60 derece FOV'da ve 4 hareketten resim. Sonuç: 872 üçgen, 13 kemik, 11 klip; tabanca modeli hâlâ düz kutu, ayrıca iyileştirilecek.

G5 Motorla gelen başlangıç oyunu (Sonnet; F3b ve F10 ile):

- [ ] Hareket, çömelme, kamera, el ve eşya yuvaları, taşıma, kapı, HUD, menü, patlayıcı bugün `game/` içinde yapıştırıcı kodla bağlı. Yeniden kullanılacak kısmı motora al, kalanını `story-engine new game <ad>` şablonu yap: komut çalışan bir birinci şahıs oyunu üretir.
- [ ] Kabul: boş klasörde `story-engine new game deneme` + derleme, elle değişiklik olmadan yürüme, zıplama, çömelme, tekerlek, silah, kırma, patlama ve kayıtla açılır. Başlangıç varlıkları kendi ürettiğimiz dosyalardır.

G7 İkinci deneme (kullanıcı, 2026-12-30 09:41, 14 dakika, kayıt `target/oynanis/kullanici-1230-0941.rec`):

- [x] Kırılan cam havada asılı görünüyor. Sebep (kayıt 4600-5600. kareler): büyük parça, ucu yere değen ince tek bir parçanın üstünde duruyor; destek kuralı yalnızca bağlılığa bakıyor, taşıma gücüne bakmıyor (`engine/src/fracture/mod.rs` `unsupported`). Alt parça açık zeminde görünmüyor. Yap: ağırlık merkezi ayağın üstünde değilse grup düşsün; cam kenarı daha okunur. (Sonnet)
- [x] Namlu ateşi tabancanın `muzzle` soketinden çıksın. (Sonnet)
- [ ] `test-dunyasi --headless` raporunda tek karede 138 bellek ayırma var (G7 öncesinde de aynı). Hangi kare, bul; oyun sırasındaysa 0 yap.

G6 Görünmeyen şeyler (bilgi, kodla doğrulandı): kamera dışındaki nesne çizilmez (`engine/src/render/submit.rs`, küre testi; ekransız bir test karesinde 309 nesnenin 301'i elendi). Görüş alanında olup duvar arkasında kalan nesne çizilir (R6 yapılmadı).

- [x] R6 kararı (2026-12-30): yapılmadı. Kullanıcı kaydında GPU ortalama 1,7-1,9 ms, %1 3,7 ms; kareyi GPU sınırlamıyor. Çok odalı büyük bir sahne 5 ms sınırını aşarsa yeniden aç.

### F13 Keskin görüntü ve ayna yansıması (kullanıcı kararı, 2026-12-30)

Hedef: `target/shots/hedef-buz.png` tarzında bir oyun (donmuş göl, karlı orman, üç karakter, buzda yansıma) bu motorla sorunsuz çalışsın. Hepsi seçenek: oyunu yapan ajan açar veya kapatır. Kapalıyken maliyet 0 ve bugünkü görüntü aynı kalır.

- [x] Çizim boyutu seçeneği: küçük çizip büyütme (varsayılan 427x240), sabit başka boyut, veya doğrudan pencere boyutunda (native; pencere değişince uyar). (Opus-1)
- [x] Keskin modda kenar yumuşatma: gerekli çıktı, FXAA seçeneği (`anti_alias`, 720p'de 0,87 ms). (Opus-1)
- [x] Ayna yansıması: malzeme seçeneği. Buz, su, cam, duvar aynası; her yöndeki düz yüzey. Hareketli ve iskeletli nesneler yansır. Yüzey görünmüyorsa geçiş hiç çizilmez; boyut, uzaklık ve sade model ayarı var. (Opus-1)
- [x] Bütçe profili: `retro` (bugünkü sınırlar, varsayılan) ve `detailed` (karakter, bitki, doku sınırları yüksek). `check` ve `pack` aynı profili okur. Sınırlar ölçümle kesinleşir. (Astra-1)
- [x] Kanıt sahnesi (`sample/winter_lake`): donmuş göl, orman, üç karakter, bank, termos. Kendi modellerimiz, hedef resmin kopyası değil. (Astra-1)
- [ ] Ölçüm, boş makinede: 427x240, 854x480, 1280x720, 1920x1080; yansıma açık ve kapalı. Kabul: 1280x720'de kare %1 ≤ 16,67 ms. Tutmazsa gerçek sayıyı yaz, sınırı gevşetme. (overseer)
- [x] Pencerede kullanıcıya göster (`lake_walk`, 30 Aralık 19:52).
- [ ] Gölge geçişi göl sahnesinde ortalama 2,1-3,2 ms, en pahalı geçişlerden biri: ucuzlat (gölgede sade model, küçük nesneleri atla). Kullanıcı görünce karar.

### F0 Kurulum ve ölçüm

- [x] Rust araç zincirini kur. (Sonnet)
- [x] Workspace: `engine`, `pack`, `game`, `bench`, `cli`. (Sonnet)
- [x] `story-engine` komut iskeleti, `--json`, sabit hata biçimi. (Sonnet)
- [x] `AGENTS.md` ilk sürümü. (Sonnet)
- [x] CPU kapsam zamanlayıcısı, GPU timestamp sorgusu, JSON çıktı. (Sonnet)
- [x] Heap sayan allocator: kare içi ayırmayı raporlar. (Sonnet)
- Kabul: boş pencere 60 FPS, CPU ve GPU süresi JSON'da, kare içi ayırma 0.
- Sonuç (2026-12-29): GEÇTİ. 3x600 kare: 60 FPS, CPU ort. 0,30-0,38 ms, GPU ort. 0,03 ms, ayırma 0.

### F1 Çekirdek

- [x] `Pool<T>`: sabit kapasite, boş liste, nesilli kimlik, yoğun aktif dizi, dolma kuralı. (Sonnet)
- [x] Kare arenası, bölge arenası. (Sonnet)
- [x] Sabit adım döngüsü ve ara değerleme. (Sonnet)
- [x] Sistem kaydı: `budget_us`, `rate`, `capacity`, `when_full` zorunlu. (Carbon)
- [x] Girdi kaydı ve aynı sonucu veren tekrar oynatma. (Sonnet)
- [x] Girdi: klavye, fare, gamepad; yeniden atanabilir. (Sonnet)
- [x] Havuz testi: rastgele 1 milyon al/bırak, eski kimlik reddi, dolu havuz. (Neon)
- Kabul: testler geçer, al/bırak sırasında ayırma 0.
- Sonuç (2026-12-29): GEÇTİ. 48 birim + 17 zorlama + 10 doküman testi, 0 ayırma, 60 FPS. Temiz ajan testi ilk denemede geçti. Neon'un bulduğu 3 hata düzeltildi.

### F2 Temel render

- [x] Vulkan kurulumu, swapchain, bellek ayırıcı, validation temiz. (Carbon)
- [x] 427x240 hedef, nearest büyütme, dither ve renk azaltma. (Sonnet)
- [x] Statik mesh, texture array, instancing, frustum culling. (Sonnet)
- [x] Mesafe sisi, gökyüzü, alpha-test. (Sonnet)
- [x] Malzeme seçenekleri: vertex titremesi, affine doku. Varsayılan kapalı; referansta belirgin değil. (Sonnet)
- [x] `run --headless`: pencere açmadan çizim, PNG ve durum JSON'u. (Sonnet)
- [x] Parçacık sistemi: 4096'lık havuz, tek instanced çizim; duman, kar, kıvılcım, toz. (Sonnet; hız Opus) 2026-12-30: adım + paketleme 4096 kar için 1100 µs yerine 240-270 µs (hedef 300, AVX2'li işlemci; AVX2'siz yaklaşık 840), eski kodla bayt bayt aynı. Çok anahtarlı duman 320, 7 efekt karışık 575 µs: oyunda sorun çıkarsa yeniden aç.
- [x] Bloom, renk LUT'u, sis rengini gökyüzünden alma; ayrı ayrı açılıp kapanır. (Sonnet)
- [x] Malzeme seçenekleri: normal map, sade metal/roughness, akış dokusu, rüzgar. (Carbon)
- [x] Özel malzeme shader'ı ve malzeme başına GPU süresi. (Carbon)
- [x] Pipeline listesini yüklemede oluşturma ve cache. (Sonnet)
- [x] Stres sahnesi: 500 çağrıyla 25.000, 50.000, 100.000 ve 200.000 üçgen. Bütçe bu sonuca göre sabitlenir. (Neon)
- Kabul: stres sahnesinde GPU ≤ 5 ms. Tutmazsa bölüm 4 bütçesi yeniden belirlenir.
- F2a sonucu (2026-12-29): GEÇTİ. 500 çağrı, ortalama GPU ms: 25k 0,6-0,8; 100k 1,1; 200k 1,4-1,5; 400k 2,0-2,1. En kötü %1: 100k 3,5; 200k 4,6; 400k 5,6-5,8. Üçgen bütçesi 100.000'de sabitlendi (ışık ve efektlere yer kalsın). CPU en kötü %1, diğer ajanlar derleme yaparken 4 ms'yi aşıyor; boş makinede tekrar ölçülecek.
- F2c (2026-12-29): GEÇTİ. Hepsi açık gece sokağı 720p'de GPU %1 kare 4,88-4,90 ms (sınır 5), 1080p'de 4,99-5,25 ms: sınırı az aşıyor. Öneri: uzaktaki nesneye 2 LOD (R12), F2d'de yapılacak.
- F2d (2026-12-30): GEÇTİ (455 test, doğrulama 0 ileti, ayırma 0). Arayüz, skinned karakter, el katmanı, paket yükleme thread'i, bloom, renk tablosu, 2 LOD, parçacık çizimi. Gece sokağı her şey açık GPU %1: 720p 4,7-4,8 ms; 1080p 5,4-5,6 ms (sınır 5, AÇIK). Saydam yüzey ve paket ışığı F2d-2'de.

- F2d-2 (2026-12-30): temiz kopyada GEÇTİ (464 test, clippy, fmt). Saydam cam (glTF BLEND, kırılan parçalar dahil), `Level::light` (pişmiş ışık yükleyici thread'de hazırlanır), ışık alan parçacıklar. Gece sahnesi hepsi açık, yük 18: GPU %1 1080p 5,00 ms (sınır 5, yedek pay YOK), 720p 4,41 ms; ayırma 0. Kalan: `game/src/view.rs` lightmap'i kendisi yükler, ışık GPU'da iki kez durur, `Level::light` ve `set_particle_probes` kullanmalı (G1 işiyle). İç içe geçen camlar yanlış sıralanabilir. Cam dolu sahnenin GPU süresi ölçülmedi.

### F3 Varlık hattı

- [x] glTF okuma, özel alanlar, vertex sıkıştırma, BC doku, mipmap. (Sonnet)
- [x] İkili paket, sürüm numarası, bozuk dosya denetimi. (Sonnet)
- [x] Displacement'ı geometri/normal map'e çevirme, tohumlu serpiştirme. (Astra)
- [x] Bütçe denetimi ve anlaşılır hata mesajı. (Sonnet)
- [~] Karakter içe aktarma: iskelet, klip, `humanoid` kemik adı denetimi. (Sonnet)
- [x] Yükleyici thread, kare başına GPU yükleme sınırı. (Carbon)
- Kabul: örnek sokak yüklenirken hiçbir kare 16,67 ms'yi aşmaz.
- F3b-1 (2026-12-29): `story-engine pack` ve `story-engine check` GEÇTİ. Kalan: `budgets.ron` değerleri yalnızca oyunda denetlenir; araç dosyaları F7 ile eklenecek; `--bake final` ve ışık önbelleği komutla denenmedi.
- F3b-2 (2026-12-29): GEÇTİ. Örnek: 26 üçgenden 8.360 üçgen, 1.585 kopya. Sınır: kırılabilir ve iskeletli mesh'te geometrik displacement yok; gerçek Blender dışa aktarımıyla denenmedi.
- F3a (2026-12-29): GEÇTİ. 100k üçgen + 50 doku: paketleme 1,4-4,2 s, yükleme 10-28 ms (makine yüklüyken), 120.000 bozuk dosya denemesinde çökme yok. Kalan F3b: CLI komutları, yükleyici thread, displacement, serpiştirme, gerçek kemik adları.

### F4 Işık

- [x] CPU lightmap pişirici: ışın izleme, dolaylı ışık, UV2 açma, kenar taşırma. (Carbon)
- [x] Probe ızgarası. (Carbon)
- [x] Lightmap'e AO ve baskın ışık yönü; gökyüzü dokusu ve sabit yansıma haritası pişirme. (Carbon)
- [x] Açılıp kapanan lamba: bölge başına en fazla 2 ayrı lightmap katmanı. (Carbon)
- [x] Nesne başına 4 dinamik ışık, tek gölge haritası, blob gölge. (Sonnet)
- [ ] Referans kareyle görsel karşılaştırma. (Astra)
- [ ] Bölüm 8.6'daki tüm tekniklerin birlikte açık olduğu sahne; her birinin ayrı GPU maliyeti. (Neon)
- Kabul: 40 sabit lambalı gece sokağı ve "hepsi açık" sahnesi GPU ≤ 5 ms. Tutmazsa sığmayan seçenek varsayılan kapalı kalır ve maliyeti yazılır.
- Canlı ışık ve gölge F2c ile bitti.
- F4a (2026-12-29): GEÇTİ. Sarı lekelerin nedeni lamba gövdesinden yansıyan ışıktı, düzeltildi. 24 paket testi geçti. Deneme sokağı, final kalite: ajan 17,1 s (yük 22), overseer 45,3 s (yük 31); yalnızca paketlemede. Paket 2,83 MB.
- F4a kalan: cephelerde hafif gürültü, lambaların yerdeki ışığı zayıf (sokak loş); örnek sahnede ışık ayarı F4b'de. Pişmiş sokak henüz Vulkan'da gösterilmedi, F2d bekliyor.

### F5 Fizik

- [x] Statik BVH, ışın ve şekil sorguları. (Carbon)
- [x] Kapsül karakter: yürüme, basamak, eğim, duvarda kayma. (Carbon)
- [x] Rigid body: kutu, küre, kapsül, hull; temas, sürtünme, uyku. (Carbon)
- [x] Menteşe eklemi: kapı, bagaj. (Carbon)
- [x] Mermi havuzu: ışınla ilerleme, isabet olayı. (Sonnet)
- [x] Rapier ile aynı sahnede doğruluk ve süre karşılaştırması. (Neon)
- Kabul: 128 uyanık cisim ≤ 1 ms, 10'lu kutu yığını 60 s devrilmez, mermi ince duvardan geçmez.
- F5a (2026-12-29): GEÇTİ. 110.000 ışın ve 22.000 süpürme kaba kuvvetle aynı. 100k üçgende ışın ortalama 4,8 µs, karakter adımı 27 µs (yük 4).
- F5b (2026-12-29): GEÇTİ. 10 kutuluk kule 60 s durdu: 6,4 mm oturma, 0,4 mm yana kayma. Enerji büyümesi adım başına en fazla %0,0001. 10.000 adım iki kez aynı. 128 uyanık cisim: ajanın düşük yükteki (5-8) ölçümü 0,58-0,87 ms; overseer yük yaklaşık 20'de 0,78-1,52 ms ölçtü. Boş makinede yeniden ölçülecek. Aynı sahnede Rapier ortalaması 0,69-1,51 ms; bizim kule Rapier'den 4 kat az çöküyor.
- F5b bilinen sınırlar: serbest dönen cisim takla atmaz, iki ayrı kutunun birleşim yerinde takılma olabilir, `fast` işaretsiz hızlı cisim ince duvardan geçebilir, karakter dönen platformla dönmez.
- Bağımsız F5b testi (2026-12-29, Astra): 17 test, 4 hata (1 mm hızlı küre ve bileşik gövde duvardan geçiyordu, tarama karşı maskeyi atlıyordu, sonsuz sönüm kabul ediliyordu). Hepsi düzeltildi.

### F6 Karakter ve hikaye

- [x] Skinned mesh, klip oynatma, geçiş, eşya bağlama noktası. (Sonnet)
- [ ] El katmanı, `use` eylemleri, bağlama noktası, animasyon olayı. (Sonnet)
- [x] `story-engine preview` komutu. (Sonnet)
- [x] Ateşli silah ve yakın dövüş kitleri, ortak `Damage` olayı, can. (Sonnet; süpürme testi Carbon)
- [ ] Tabanca, tüfek ve kılıcı yalnızca RON + varlıkla ekleme testi. (Neon)
- [~] Etkileşim: bakış ışını, ipucu yazısı, tut/incele/kullan. (Sonnet)
- [~] Hikaye verisi: bayrak, tetikleyici, diyalog dallanması, zaman çizelgesi. (Sonnet)
- [~] Altyazı, Türkçe karakter, dil tablosu. Varsayılan: satırda 40 karakter, 2 satır, saniyede 17 karakter, 5/6-7 s, yazı en az 46 px (1080p), arkada yarı saydam kutu. Kaynak: [Game Accessibility Guidelines](https://gameaccessibilityguidelines.com/if-any-subtitles-captions-are-used-present-them-in-a-clear-easy-to-read-way/), [Netflix](https://partnerhelp.netflixstudios.com/hc/en-us/articles/217350977). (Sonnet)
- [x] NPC: yol noktası, bakma, konuşma pozu. (Sonnet)
- Kabul: "pasaport ver, nöbetçi incele, bariyer aç" sahnesi yalnızca veri dosyası + dar API ile çalışır.
- F6a (2026-12-29): hikaye mantığı bitti ([~] işaretliler). Kalan F6b: ekrana yazı çizme, bakış ışınını fiziğe, sesi ve animasyonu motora bağlama.
- F6b animasyon (2026-12-29): GEÇTİ, işlemci tarafı bitti: 12 karakter x 48 kemik, olay, bağlama noktası, bakış. Ajanın ölçümü ortalama 0,095 ms. Kalan: GPU'da çizme ve glTF'ten doldurma.
- F6e NPC (2026-12-29): GEÇTİ. 16 NPC, 60 Hz'de ortalama 0,154 ms, %1 0,223 ms (yük 11); 10 Hz'de 0,013 ms; ayırma 0. Kalan: çizim (F2d) ve bağımsız test.
- Bağımsız NPC testi (2026-12-29, Astra): 28 test, 10 hata; hepsi düzeltildi (Sonnet), 28 test geçiyor.
- Bağımsız F6 testi (2026-12-29, Neon): yalnızca dokümanla yazılan program 3. denemede derlendi. 19 zorlama testi; 2 küçük hata bulundu ve düzeltildi. Denenmedi: gerçek ses cihazı, ses akışı, yakın dövüş taraması.

### F7 Araç ve uzun yol

- [x] Dört ışınlı süspansiyon, motor, fren, direksiyon, arcade tutuş. (Carbon)
- [x] `VehicleModel` arayüzü, su yüzeyi, `Boat` modeli. (Carbon)
- [x] Kokpit göstergeleri, iç ve dış kamera, binme/inme. (Sonnet)
- [x] Dönen yol parçaları, orijin kaydırma. (Carbon)
- [x] 10 dakikalık otomatik sürüş testi. (Astra, bağımsız: 2 saat, 241 km, ayırma 0; 11 kusur bulundu, Opus düzeltti, 32/32 geçiyor. El freni zayıflığı kusur değil, hesapla aynı.)
- Kabul: 10 dakikada RAM artışı yok, bölge geçişinde takılan kare yok. Tekne dalgada 5 dakika devrilmeden yüzer. Araba ve tekne aynı koltuk, kamera ve girdi kodunu kullanır.
- F7 motor tarafı (2026-12-30, Opus): temiz kopyada 550 test + araç 22 + fizik 63 + `play_stress` 25 + `tour` GEÇTİ. 10 dakikada 20 km, 99 orijin kaydırma, ayırma 0. Adım (yük 13): 8 araba ortalama 40, %1 53, en kötü 106 µs. Fizik çekirdeğinde hata düzeldi: hızlı cisim komşu karonun köşesinden 7,4 m/s savruluyordu. Sınır: `StaticWorld` orijinle kaymaz, yol ayrı bölge ister. Kalan: oyuna bağlama (Sonnet), bağımsız test, elle sürüş hissi.
- F7 oyun tarafı (2026-12-30, Sonnet): Avlu / Yol / Göl (F1 F2 F3 veya menü). Temiz kopyada 556 test + uzun oyun testleri 18 GEÇTİ. Yol: adım 0,07-0,09 ms, GPU %1 3,8-5,2 ms; göl: GPU %1 2,3 ms (yük 9-17). Kalan: pencerede deneme, gamepad, ses; el freni 25 m/s'den 5 saniyede ancak 10 m/s'ye iniyor (Astra-1 bakıyor); dalga tepesi iskele tahtasını 7 cm aşabiliyor; yolda ve gölde eller, lastik dumanı, su serpintisi, lamba ışığı yok.
- F7 varlıkları (2026-12-30): araba 4.588, tekne 1.874, yol 6.792, göl 3.204 üçgen; denetim GEÇTİ. Saydam cam F2d-2 ile gelecek (2 uyarı).

### F8 Parçalama

- [x] `pack` içinde Voronoi kesme, iç yüzey dokusu, hull, komşuluk maskesi. (Carbon)
- [x] Çalışırken değiştirme, kopma, bağlılık taraması, parça havuzu. (Carbon)
- [ ] 4 malzeme deseni, toz ve ses olayı. (Sonnet)
- [x] Aynı karede 8 nesne kırma testi. (Astra) 12 test geçti, 3 kusur bulundu ve düzeltildi: kayıtta değişmiş gövde kimliği ve hız artık E0802 verir; çok uzaktan gelen darbe en yakın parçayı koparır.
- Kabul: test sahnesinde kare ≤ 16,67 ms, ayırma 0, kapalı mesh hacmi ile parça hacmi farkı ≤ %1.
- F8a (2026-12-29): GEÇTİ. Hacim farkı en fazla %0,00000013. Kesme 6-55 ms, yalnızca paketlemede.
- F8b (2026-12-29): işlemci tarafı GEÇTİ. 8 nesne x 24 parça aynı adımda: ortalama 0,32 ms, %1 1,56 ms, en kötü adım 3,3 ms, ayırma 0 (yük 13). Adım başına en fazla 64 parça doğar, nesne ikiye bölünmeden doğar. Kalan: malzeme başına toz ve ses, paketten bağlama, bağımsız test (Neon).

### F9 Ses, kayıt, menü

- [x] 32 kanallı mikser, 3B ses, iç/dış filtre, akış. (Sonnet)
- [x] Kontrol noktası kaydı: bayraklar, konum, envanter. Geçici dosyaya yazıp yeniden adlandırma. (Sonnet)
- [~] Menü: ses, fare, dil, altyazı boyutu, dither, pencere. (Sonnet)
- Kabul: kayıt sırasında süreç öldürülünce eski kayıt açılır.
- Ses (2026-12-29): GEÇTİ. 32 adet 3B ses bir çekirdeğin %0,6'sı; perde değişimiyle %1,8; hepsi duvar arkası filtreliyse %2,4 (hedef %2, uç durum, kabul edildi).
- Kayıt (2026-12-29): GEÇTİ. 300 kez öldürülen yazma sürecinde 300 açılabilir kayıt. Arayüz verisi hazır, GPU çizimi ve ayarları motora uygulama kaldı.
- Tam kayıt (2026-12-30): GEÇTİ (460 test). `Bodies` dahil bütün durum kaydedilir, yükleyince bit düzeyinde aynı devam; 20 rastgele kayıt noktası, 100.000 bozuk kayıt paniksiz. 512 cisim, 5.068 temas: yakalama 0,31 ms, dosya 3,3 MB, okuma + yükleme 122 ms (yük 28). 30 dakika sınırı kalktı.

### F10 AI katmanı ve örnek oyun

- [ ] API'yi gözden geçir, tekrarlanan yolları sil, sürüm 1 olarak sabitle. (Carbon)
- [~] `api.md`, `costs.md`, `errors.md` üretimi ve CI güncellik denetimi. (Sonnet) `errors.md` ve `costs.md` üretiliyor, `errors.md` güncelliğini test denetliyor; `api.md` yok.
- [x] `bench` gerileme kapısı. (Sonnet) `bench --save-baseline` / `--baseline`: sayılar tam eşit, GPU ortalaması +%30, ana thread süresi +%60. Planlanan %5 bu makinede gürültü yüzünden tutmuyor. GPU %1 kapıdan çıkarıldı: tümleşik GPU saati 100-1300 MHz arasında gezdiği için aynı derleme 1,46 veya 4,27 ms veriyor.
- [ ] `techniques.md`: bölüm 8.6 tablosu, örnek ve ölçülen maliyetle. (Sonnet)
- [ ] `systems.md`: ajanın kendi sistemini yazma rehberi. (Sonnet)
- [ ] 5 dakikalık örnek: avluda sigara, arabaya binme, gece sürüşü, kontrol noktası, kırılan bir cam. (Sonnet, varlıklar Astra)
- [ ] Genişletme testi: ajan, motorun bilmediği bir şeyi (kanca) `engine/` klasörüne dokunmadan ekler. (Neon)
- [ ] Uçtan uca ajan testi: temiz bağlamlı ajan yalnızca dokümanla 1 dakikalık oyun ve bir özel sistem yazar. (Neon)
- [ ] Linux ve Windows paketi. (Sonnet)
- Kabul: örnek oyun ve ajanın yazdığı oyun bölüm 4 bütçelerini tutar. Ajan motor kaynak kodunu okumadan bitirir.

- F10 parçaları (2026-12-30): `story-engine explain --markdown`, `story-engine new system`, `costs` örneği commit edildi, 497 test GEÇTİ. `new scene` ve `new prop` yok (sahne biçimi yok).
- Sakin makine ölçümü (2026-12-30 03:58, yük 1): gece sahnesi hepsi açık 1080p kare %1 16,67 ms, en kötü 16,84; GPU %1 4,5-5,1 ms, ortalama 2,0-2,8. Kullanıcı kaydı 720p: kare %1 17,7 ms, en kötü 28 ms; en kötü adım 21 ms. Gece sahnesi 60 FPS TUTUYOR, oyunda tek tük uzun simülasyon adımı var (G2).

### F10b Dağıtım paketi: tek zip (kullanıcı kararı, 2026-12-30)

Oyun yapmak isteyen kişi ajana yalnızca bu zip'i ve hikayesini verir; ajan aradığı her şeyi içinde bulur. Sıra: G5 (`story-engine new game`), F10 örnek oyun, sonra bu paket.

- [ ] İçerik: motor (Linux + Windows), temel asset paketi, ajan bilgi dosyaları, küçük çalışan örnek oyun. Tek komutla üretilir, sürüm numarası taşır.
- [ ] En baştaki README kurulması gerekenleri yazar (Rust, `glslc`/shaderc, Vulkan 1.3 sürücüsü; Windows ve Linux için ayrı ayrı, kopyalanacak komutlarla). Temiz makinede denenir. (Sonnet)
- [ ] Ajan bilgisi: kısa giriş dosyası + konu başına sayfa. Tek dev dosya yok; giriş dosyası konu listesinden doğru sayfaya gönderir. (Sonnet)
- [ ] Temel assetler: yalnızca en temel eşya, ekipman, duvar, zemin, kapı, pencere, mobilya, insan, eller. Amaç örnek olmak ve hızlıca oynanabilir demo kurmak; hikayeye özel modeli ajan kendisi yapar. (Astra)
- [ ] Katalog: her asset için ad, resim, ölçü, üçgen sayısı, yuva/düğüm adları, etiket; metin olarak aranabilir. Resimler `story-engine preview` ile üretilir. (Sonnet)
- [ ] Yeni asset yapma rehberi: aynı tarz, ölçü ve bütçe, üretici örneği, `story-engine check` + `story-engine preview` ile denetim. (Astra)
- [x] Assetler, örnek oyunlar ve şablonlar motor lisansından ayrı: CC0 1.0 (kullanıcı kararı, 2026-12-30; `LICENSE` bölüm 1 "Sample Material", `licenses/CC0-1.0.txt`). Pakete giren her dosya kendi üretimimiz olmalı; başkasının dosyası varsa ayrıca işaretlenir.
- [ ] Kabul: motoru tanımayan temiz bağlamlı ajan, yalnızca zip ve kısa bir hikayeyle oynanabilir demo yapar; takıldığı her yer paket hatası sayılır.
- [ ] Depoda yalnızca motor ve ajanlara motoru anlatan `.md` dosyaları kalır; assetler ve toplu zip web sitesinde durur (kullanıcı kararı, 2026-12-30). Taşınacak: `game/`, `sample/`, plan ve kayıt dosyaları (`yapılacaklar.md`, `şema.md`, `anlık.md`, `logbook.md`). Önce karar: `story-engine-game` ve `pack` testleri `game/assets` kullanıyor; taşımadan önce motor testleri kendi küçük üretilmiş verisiyle çalışmalı. Geliştirme deposu özel (private) olabilir.
- [ ] Web sitesi: zip ve asset indirme, sürüm listesi. Paket bittikten sonra planlanır.

### F10c Oyun yapma skill'i ve rehber (kullanıcı kararı, 2026-12-30; Neon istendi, kotası bitik: Astra yazar, Neon 4 Ocak sonrası gözden geçirir)

Kişi ajana "Story Engine ile oyun yapalım" der ve yalnızca hikayesini verir.

- [ ] `skill/story-engine-game/`: hikayeyi al, parçalara böl, oyun planı, aşamalar, aşama başına bölgeler, bölge haritaları, karakter listesi ve modelleri, bölge modelleri, assetler, birleştirme, animasyon, hikaye bağlama, ışık, deneme, paket. Her adımda girdi, çıktı dosyası, denetim, hata durumunda yapılacak. Şablonlar dahil. (Astra)
- [ ] `docs/guide/`: baştan sona "ne nerede, nasıl yapılır, nasıl değiştirilir"; giriş sayfasında iş dizini, konu başına sayfa, lisans kopyası (`docs/guide/license/`). `docs/ai` kopyalanmaz, bağlantı verilir. (Astra)
- [ ] `TODO(game-api)` yerleri: `fps::Game` ve `story-engine new game` yayınlanınca doldur.
- [ ] Tasarımı gözden geçirme. (Neon, 4 Ocak sonrası)
- [ ] Bağımsız deneme: motoru bilmeyen başka modelden ajan, skill + rehber + kısa hikaye ile oynanabilir demo yapar.

### F11 Devir teslim

- [ ] `yapılacakskill.md` bölüm 9 denetim listesini tamamla. (Ana ajan)
- [ ] Temiz bağlamlı ajan yalnızca bu dosya ve motorla küçük sahne çalıştırır, skill taslağı çıkarır. Taslak atılır, dosya düzeltilir. (Neon)
- Kabul: ajan ek soru sormadan motoru çalıştırır ve bölüm 6 yapısında taslak üretir.

### F12 Diğer motorlarla kıyaslama

Kullanıcı kararı (2026-12-29): en sonda yapılır, F11 bitmeden başlamaz.

- [ ] Aynı sahneyi (aynı modeller, dokular, ışıklar, kamera yolu, çözünürlük) Godot, Unity ve Unreal'da kur. (Sonnet)
- [ ] Aynı makinede, boşta, release derlemeyle ölç: ortalama ve en kötü %1 kare, CPU, GPU, RAM, GPU belleği, açılış süresi, paket boyutu, takılma sayısı. (Neon)
- [ ] Her motorda o motorun kendi hızlı ayarlarını kullan; ayarları rapora yaz. Kaybettiğimiz kalemler de yazılır.
- Kabul: rapordaki her sayı tekrar çalıştırılabilen bir komuttan gelir. Bu rapordan önce "şu motordan hızlı" denmez.

## 11. Riskler

| Risk | Önlem |
|---|---|
| Kendi fiziğimiz kararsız olur | Dar şekil listesi, Rapier karşılaştırması. F5 kabulü iki turda geçmezse kullanıcıya hazır motor sorulur |
| Lightmap pişirici uzar | Önce doğrudan ışık, sonra dolaylı ışık |
| Lightmap hikayede ışık değişimini kısıtlar | Bölge başına 2 ayrı katman, gerisi dinamik ışık |
| Eski GPU Vulkan 1.3 desteklemez | F10'da gerçek cihaz listesi çıkar, açılışta anlaşılır hata |
| Windows'ta sorun geç çıkar | F2 sonunda Windows derlemesi denenir. Test makinesi henüz belli değil |
| AI'ın ürettiği animasyon kötü görünür | Ortak iskelet, hazır klip desteği, `story-engine preview` ile görsel kontrol |
| Efektler üst üste binip bütçeyi aşar | Hepsi seçmeli, ayrı ölçülür, birlikte test edilir |
| Kitler motoru şişirir | İlk sürümde yalnızca 4 kit; kullanılmayan derlenmez |
| Doküman koddan geri kalır | API, maliyet ve hata sayfaları üretilir; tarifler CI'da çalışır |
| Ajan bütçeyi yükselterek sorunu gizler | Her sapma `check` raporunda görünür |
| Zorunlu alanlar ajanı yorar | Şablon doldurur; ajan testinde takılma sayılır |
| Devir dosyası eskir | Her faz sonunda güncellenir, F11'de temiz ajanla denenir |
| Motor biter, oyun çıkmaz | Her faz örnek oyunun bir parçasını çalıştırır |

## 12. Araştırma kaynakları

Araştırmayı Haiku yaptı. "Özet" = yalnızca arama sonucu özeti görüldü, sayfa açılmadı.

| # | Kaynak | Plana etkisi |
|---|---|---|
| K1 | [Intel Xe-LP rehberi](https://www.intel.com/content/www/us/en/developer/articles/guide/lp-api-developer-optimization-guide.html) | Üçgen/piksel oranı 1:4 altı (öneri), az render target, BC doku, CPU occlusion |
| K2 | [Object Pool](https://gameprogrammingpatterns.com/object-pool.html) | Boş listeyle O(1) al/bırak, dolma kuralları, tam sıfırlama |
| K3 | [Handles are the better pointers](https://floooh.github.io/2018/06/17/handles-vs-pointers.html) | Nesilli kimlik |
| K4 | [Fix Your Timestep](https://www.gafferongames.com/post/fix_your_timestep/) | Sabit adım, ara değer, adım sınırı |
| K5 | [Unity shader ısıtma](https://docs.unity3d.com/6000.1/Documentation/Manual/shader-prewarm.html) | İlk kullanımda takılma; çözüm yüklemede hazırlama |
| K6 | [Microsoft BC sıkıştırma](https://learn.microsoft.com/en-us/windows/win32/direct3d10/d3d10-graphics-programming-guide-resources-block-compression) | BC1 4 bpp, BC3 8 bpp; 32 bit renge göre %75'e kadar küçük |
| K7 | [vkguide indirect draw](https://vkguide.dev/docs/gpudriven/draw_indirect/) | GPU-driven yol C önceliğinde kaldı |
| K8 | [PS1 grafikleri](https://hackaday.com/2026/02/06/why-playstation-graphics-wobble-flicker-and-twitch) | Affine doku, tamsayı köşe, nearest filtre |
| K9 | [Quake PVS](https://fabiensanglard.net/quakeSource/quakeSourceRendition.php) (özet) | Önceden hesaplanan görünürlük; bizde bölge/portal |
| K10 | [HDRP gölge güncelleme](https://docs.unity3d.com/Packages/com.unity.render-pipelines.high-definition@16.0/manual/shadow-update-mode.html) (özet) | Sabit gölgeyi her kare çizmeme |
| K11 | [Unreal Chaos kırma](https://dev.epicgames.com/documentation/en-us/unreal-engine/fracturing-geometry-collections-user-guide) (özet) | Önceden Voronoi kırma |

### Benzer oyunların mağaza gereksinimleri

| Oyun | Minimum | Disk |
|---|---|---|
| [Mouthwashing](https://store.steampowered.com/app/2475490/Mouthwashing/) | i5-6300HQ, 8 GB RAM, GTX 560 | 3 GB |
| [Fears to Fathom: Ironbark Lookout](https://store.steampowered.com/app/2506160/Fears_to_Fathom__Ironbark_Lookout/) | i5-2300, 8 GB RAM, GTX 650 Ti | 5 GB |
| [Iron Lung](https://store.steampowered.com/app/1846170/Iron_Lung/) | Son 10 yılın CPU ve GPU'su, süre 1 saatin altında | 200 MB |

### Varlık kaynakları ve lisans (2026-12-29)

| Kaynak | Ne için | Lisans | Not |
|---|---|---|---|
| [Quaternius Universal Animation Library](https://quaternius.com/packs/universalanimationlibrary.html) | İnsan animasyonu | CC0 (sayfa okundu) | `humanoid` iskelet adayı. GLB var. Kemik sayısı ve klip adları indirince doğrulanacak |
| [KayKit Adventurers](https://kaylousberg.itch.io/kaykit-adventurers) | Karakter | CC0 (sayfa okundu) | glTF var. Animasyon paketi ayrı |
| [Poly Haven](https://www.polyhaven.com/license), [ambientCG](https://ambientcg.com/) | Doku | Ticari kullanım ve dağıtım serbest | Küçültülüp BC'ye çevrilir |
| [Kenney](https://kenney.nl/support) | Eşya, bina | CC0 (yalnızca özet) | Paketteki lisans dosyası okunmadan kullanılmaz |
| [Freesound](https://freesound.org/help/faq/) | Ses | Kayıt başına değişir | Yalnızca CC0. BY-NC reddedilir |
| Mixamo, CMU mocap türevleri | - | Şartlar resmi sayfadan doğrulanamadı | Kullanılmaz |

- Her dış varlık `game/assets/LICENSES.md` içine kaynak, lisans ve tarihle yazılır.
- Vulkan 1.3: Mesa RADV'de GCN 1'den itibaren var (sayfa okundu). NVIDIA Kepler kaynakları çelişiyor. Intel Gen9 ve Windows AMD doğrulanmadı. Karar: 1.3 kalır, desteklemeyen kartta kodlu hata.
- Blender komutu: `blender -b dosya.blend --python export.py -- <argümanlar>`. Özel alan aktarımı F3'te örnek nesneyle denenecek.

### Araştırmada bulunamayanlar

- Tekniklerin tek tek kaç ms kazandırdığına dair güvenilir ölçüm. Kendi `bench` sonucumuz esas alınır.
- Referans görseldeki oyunun adı ve motoru.
- Küçük oyunlarda çizim çağrısı ve gölge ışığı sorunlarını sayıyla anlatan geliştirici yazısı.
- Bölüm 2'deki sistem listesi görsellerden ve genel bilgiden çıkarıldı, kaynaklı değil.
