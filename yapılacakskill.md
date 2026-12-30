# Yapılacak skill: devir dosyası

Durum: BAŞLANGIÇ SÜRÜMÜ. Motor henüz yazılmadı. `[PLAN]` etiketli bilgiler değişebilir.

## 0. Bu dosyayı alan ajana

Bu dosya, `story-engine` motorunu kullanmayı ve ondan bir skill yazmayı anlatır. Skill bu projede yazılmaz; onu sen yazacaksın.

1. Bölüm 1-4'ü oku: motor nedir, nasıl kullanılır.
2. Bölüm 5'i oku: optimizasyon bilgisi. Skill'in asıl içeriği budur.
3. Bölüm 6-7'ye göre skill'i yaz ve sına.
4. Bölüm 8'e bak: motor yapılırken gerçekten yaşanan hatalar. Skill'de önceliği bunlara ver.

Etiketler:

- `[PLAN]`: tasarlandı, henüz yok.
- `[VAR]`: kodda var, testi geçti.
- `[ÖLÇÜLDÜ]`: sayı `bench` sonucundan geldi; makine ve tarih yanında yazar.

Skill'e yalnızca `[VAR]` ve `[ÖLÇÜLDÜ]` bilgileri kesin ifadeyle yaz. Bu dosya ile kod çelişirse kod doğrudur.

## 1. Motor nedir `[PLAN]`

- Rust + Vulkan 1.3. Kısa, hikayeli, birinci şahıs, low-poly 3D oyunlar için.
- Uygun: yürüme, etkileşim, diyalog, araba sürme, az sayıda düşman, seçili nesnelerin kırılması.
- Uygun değil: açık dünya, çok oyunculu, her şeyin kırıldığı oyun, gerçekçi grafik.
- 3D sahne 427x240 çizilir ve büyütülür. Arayüz tam çözünürlüktedir.
- Oyun = Rust kodu + RON verisi + glTF sahneleri.

## 2. Motor nasıl kullanılır `[PLAN]`

```
story-engine new scene/system/prop <ad>    şablon üret
story-engine check                         veri, varlık ve bütçe hataları
story-engine run --headless --frames 600   ekransız çalıştır, PNG + durum JSON'u al
story-engine bench                         sistem başına süre ve önceki sonuçla fark
story-engine explain <kod>                 hatanın nedeni ve düzeltilmiş örnek
```

Çalışma sırası: `AGENTS.md` oku, ilgili `docs/ai/` sayfasını aç, şablon üret, yaz, `check`, `run`, `bench`.

Dar API: `spawn`, `raycast`, `play`, `say`, `set_flag`, `on_trigger`, `on_interact`.

Kırılabilir nesne: glTF özel alanına `breakable=true` ve `break_material` yaz. Yazılmayan nesne kırılmaz.

## 3. Kendi sistemini yazma `[PLAN]`

Dört alan zorunludur: `budget_us`, `rate`, `capacity`, `when_full`.

Sıklık seçerken yukarıdan aşağı in, ilk yeterli olanda dur:

1. Olay (`Event`): kapı açıldı, bölgeye girildi.
2. Düşük sıklık (`Hz(10)`): NPC kararı, uzaklık kontrolü.
3. Yalnızca yakındaki veya görünen nesneler.
4. Her kare (`EveryFrame`): kamera, girdi, animasyon.

### Oyuna içerik ekleme `[PLAN]`

- `engine/` değiştirilmez. Her şey `game/` içindedir.
- Önce hazır kit: ateşli silah, yakın dövüş, tekerlekli araç, tekne. Model, animasyon ve RON ayarı yeter.
- Kit yetmezse özel sistem yaz; ışın, süpürme, kuvvet, eklem, olay ve havuzu kullan.
- Karakter: glTF, en fazla 48 kemik. İnsanlar ortak `humanoid` iskeletini kullanır.
- Vuruş ve ses anı animasyon olayıyla belirlenir, kodda sayaçla değil.
- Tüm silahlar `Damage` olayı üretir. Hedef, silahın türünü bilmez.
- Yeni araç: `VehicleModel` yaz; koltuk, kamera ve girdi hazırdır.
- Animasyonu `story-engine preview` ile kare kare kontrol et.

## 4. Bütçeler `[PLAN]`

Hedef makine: i7-1165G7, Iris Xe. Bunlar hedeftir, ölçüm değildir.

| Kalem | Sınır |
|---|---|
| Kare | 16,67 ms (60 FPS) |
| CPU / GPU | 4 ms / 5 ms |
| Fizik / oyun kodu | 1 ms / 1 ms |
| Görünen üçgen / çizim çağrısı | 100.000 / 500 |
| Dinamik ışık / gölge veren | 16 / 1 |
| Doku | 256x256; el ve belge 512x512 |
| Kare içi heap ayırma | 0 |

## 5. Skill'de olması gereken optimizasyon bilgisi

Bu bölüm başka motorlarda da geçerlidir.

### İş akışı

1. Hedef makineyi, FPS'i ve bütçeyi yaz.
2. Değiştirmeden önce ölç.
3. Darboğazı ayır: CPU, GPU, bellek, yükleme.
4. En büyük tek sorunu düzelt.
5. Aynı sahneyle yeniden ölç. İyileşme yoksa geri al.
6. Bütçe tutunca dur, önce/sonra sayılarını raporla.

### Belirti ve çözüm

| Belirti | Olası neden | Çözüm | Ne zaman yapma |
|---|---|---|---|
| Çözünürlük düşünce hızlanıyor | GPU piksel yükü | İç çözünürlük, daha az üst üste saydam yüzey, ucuz shader | Darboğaz CPU ise |
| Çözünürlük değişince fark yok | CPU, çizim çağrısı veya üçgen | Instancing, birleştirme, culling, LOD | Çağrı sayısı zaten düşükse |
| İlk kez görünen efektte takılma | Shader derleme | Pipeline'ı yüklemede hazırla | - |
| Düzenli aralıkla takılma | GC veya bellek ayırma | Nesne havuzu, arena, ön ayırma | - |
| Ateş edince yavaşlama | Mermiyi oluşturup silme, mermiyi rigid body yapma | Havuz + ışınla ilerleme | Yavaş ve seken bomba rigid body olabilir |
| Bölge geçişinde takılma | Ana thread'de yükleme | Arka plan yükleme, kare başına sınır | - |
| Lamba arttıkça yavaşlama | Her lambaya canlı gölge | Lightmap, tek dinamik gölge, blob gölge | Işık gerçekten hareket ediyorsa |
| Duran eşyalarla fizik pahalı | Uyku yok veya uyku bozuluyor | Uyku, her kare kuvvet uygulamama | - |
| Hızlı nesne duvardan geçiyor | Tünelleme | Yalnızca o nesneye CCD veya ışın | Tüm nesnelere açma |
| Kırılınca donma | Çalışırken mesh kesme | Önceden kırılmış parçalar, parça havuzu | - |
| Bellek sürekli artıyor | Kapanan bölge bırakılmıyor | Bölge arenası, kaynak sahipliği | - |

### Nesne havuzu

- Yer yüklemede bir kez ayrılır. Nesne silinmez, "boş" işaretlenir.
- Nesneyi haritada uzağa taşımak havuz değildir; orada da işlenir.
- Boş liste al/bırakı O(1) yapar. Alırken bütün alanlar sıfırlanır.
- Kimlik nesil sayacı taşır. Eski kimlik yeni nesneye dokunamaz.
- Dolma davranışı baştan seçilir: en eskiyi al, atla veya reddet.

### Az poligonlu varlık yapma

Amaç: ağır içeriği `pack` reddetmeden önce, model yapılırken önlemek.

Başlangıç bütçeleri `[PLAN]`, motor ölçümüyle güncellenecek:

| Varlık | Üçgen |
|---|---|
| Küçük eşya | 100-800 |
| Ağaç, çalı | 300-1.000 |
| Bina | 500-3.000 |
| Birinci şahıs eller, silah | 3.000 |
| Yakın NPC | 3.000 |
| Araç, dıştan / sürülebilir iç mekanlı | 5.000 / 10.000 |
| Aynı anda görünen toplam | 100.000 |

- Toplam sınır tek tek sınırlardan önce gelir. 12 yakın NPC tek başına 36.000 üçgendir.
- Ayrıntıyı geometriyle değil dokuyla ver: tuğla, pencere, düğme, cep.
- Siluete katkısı olmayan kenarı sil. Hiç görünmeyen yüzeyi (alt, arka, iç) sil.
- Subdivision ve yüksek segmentli bevel kullanma. Silindire 6-12 kenar yeter.
- Aynı nesneyi kopyalama, instance yap. Binayı tekrar eden modüllerden kur.
- Az malzeme: nesne başına 1, zorunluysa 2. Küçük eşyalar ortak doku kullanır.
- Çarpışma için görünen mesh'i değil kutu, kapsül veya basit hull kullan.
- Uzaktaki nesneye ayrı sade model (LOD) veya düz kart ver.
- Dışa aktarmadan önce modifier'ları uygula, üçgen sayısını yaz, `story-engine check` çalıştır.

### Kullanıcı teknik adı verirse

"Bloom, PBR, AO, displacement kullan" gibi istek geldiğinde:

1. Her adın amacını bul: derinlik, parıltı, temas gölgesi, renk havası.
2. Motorun karşılığına bak (`docs/ai/techniques.md` `[PLAN]`).
3. Ucuzdan pahalıya seç: pişir, dokuya koy, tek geçişe ekle, en son canlı hesapla.
4. Teker teker aç, her birinin GPU maliyetini ölç.
5. Bütçe aşılırsa görüntüye en az katkı vereni kapat.
6. Yapılamayanı veya karşılıkla yapılanı kullanıcıya açıkça yaz.

### Hazır varlık kullanma

- Önce CC0 kaynak ara: insan animasyonu için Quaternius, karakter için KayKit, doku için Poly Haven ve ambientCG.
- Ses ararken her kaydın lisansına ayrı bak. "NC" yazan ticari oyunda kullanılamaz.
- Kaynak, lisans ve tarihi `game/assets/LICENSES.md` dosyasına yaz. Lisansını bulamadığın varlığı kullanma.
- Hazır model de bütçeye uymalı. İndirdikten sonra üçgen, doku ve kemik sayısını kontrol et.

### Uyarı işaretleri

- Her kare nesne oluşturma, sahnede arama veya metin birleştirme.
- Ölçmeden "optimize ettim" deme.
- Bütçeyi aşınca sınırı yükseltme.
- Aynı anda birçok şeyi değiştirip hangisinin işe yaradığını bilememe.
- Ortalama FPS'e bakıp en kötü %1 kareyi görmezden gelme.
- Bütçe tutmasına rağmen karmaşık optimizasyon ekleme.

## 6. Skill nasıl yazılmalı

```
<skill-adı>/
  SKILL.md               tetikleyiciler, iş akışı, belirti tablosu, uyarı işaretleri
  references/
    render.md  physics.md  memory.md  loading.md
    assets.md            az poligonlu model, doku, sahne kurma
    story-engine.md         yalnızca bu motorun komutları, API'si, bütçeleri
```

- Üst bilgide `name` ve `description` olmalı. `description` skill'in ne zaman açılacağını söyler; iş akışını özetlemez.
- Tetikleyici örnekleri: oyun yazma, oyun modeli veya Blender sahnesi yapma, low-poly, FPS düşük, takılma, kasma, optimize et, `story-engine`.
- `SKILL.md` en fazla 200 satır. Ayrıntı `references/` içinde kalır ve yalnızca gerekince okunur.
- Her teknik: belirti, ölçme yolu, çözüm, ne zaman kullanılmaz.
- Motor bilgisi genel bilgiden ayrı dosyada durur. Genel kısım motorsuz da işe yarar.
- Emir kipi ve somut sayı kullan. Ölçülmemiş kazanç iddiası yazma.

## 7. Skill nasıl sınanmalı

1. Dört görev seç: yağmurlu sokak, 200 mermili atış alanı, kırılan camlı oda, Blender'da bütçeli low-poly araba.
2. Temiz bağlamlı ajanlara önce skill'siz yaptır, hataları kaydet.
3. Skill'i bu hatalara göre yaz, aynı görevleri skill'li yaptır.
4. Karşılaştır: bütçeyi tutma, en kötü %1 kare, ayırma sayısı, harcanan token.
5. Fark yoksa skill'i düzelt. Uzunluğu değil, yanlış anlaşılan yeri değiştir.

## 8. Motor yapılırken öğrenilenler

Her fazın sonunda doldurulur. Yalnızca gerçekten yaşanan ve ölçülen şeyler yazılır.

| Faz | Sorun | Neden | Çözüm | Önce / sonra | Skill'e yazılacak ders |
|---|---|---|---|---|---|
| F2b | Hızlandırılan parçacık kodu farklı sonuç verdi ve karışık sahnede eskisinden yavaştı | Yalnızca tek efektli sahne ölçüldü, eski kodla bayt karşılaştırması yapılmadı | Eski kodu testte referans tut, aynı tohumla baytları karşılaştır; düz döngü yaz, derleyici iki işlemci için ayrı vektörlesin | 1100 µs, sonra 270 µs; karışık sahne 1216, sonra 575 µs | Hızlandırmayı en az üç farklı sahnede ve eski kodla bayt bayt sına; elle SIMD yazmadan önce düz döngüyü ölç |
| Süreç | Derlemeler gece boyunca yavaşladı | Ajanlar temiz kopyayı `/tmp` içinde derledi; `/tmp` RAM'de, 7,2 GB doldu ve makine takasa girdi | Derleme klasörü diskte olsun; `df -h /tmp` ve takası izle | `/tmp` 7,2 GB, sonra 3,5 GB | Ajan görevine derleme klasörünün yerini açıkça yaz |
| F7 | Araba karo birleşimlerinde yana savruldu | İleriye bakan temas, yüzeyi sonsuz düzlem saydı; 1,5 cm yandan geçen köşe 7,4 m/s itti | Temastan önce süpürme ile gerçekten değip değmediğine bak | 7,4 m/s yan itme, sonra 0 | Hızlı cismi köşenin hemen yanından geçirerek de sına |
| G3 | 6 mm duvar patlama hasarını geçirdi | Işın denetimindeki sabit 1 cm pay ince duvarı da atladı | Pay içinde hedef yüzeyinin arkasından geri ışın at, duvar tamamen önde mi bak | 5 bağımsız testten 4 hata | Sabit uzaklık payı kullanan her denetimi, paydan ince engelle sına |
| G4 | Yeni animasyon verisi tek başına 26 testi düşürdü | Veri dosyası, kodda henüz olmayan `release` olayına bağlıydı | Birbirine muhtaç teslimleri birlikte sına ve commit et | 26 hata, sonra 530 geçti | Veri ve kod ayrı ajandaysa ortak adları görev metnine yaz |
| F2c | Ortalama GPU süresine bakarak ayar yapmak yanılttı | GPU saat hızı yüke göre değişiyor | En kötü %1 kareyi karşılaştır | ortalama 2,0-2,3; %1 kare 4,9 ms | GPU ayarını ortalamayla değil p99 ile yap |
| F2c | Sis çok pahalıydı | Gökyüzü rengi her pikselde hesaplanıyordu | Köşe başına hesapla | yaklaşık 170 shader komutu eksildi | Yavaş değişen değeri pikselde hesaplama |
| F2c | Her özelliğe ayrı pipeline gerekir sanıldı | - | Dallanmalı tek shader + önce alpha derinlik geçişi | 4,5 ms'den 3,7 ms'ye, 6 pipeline | Pipeline sayısını ölçmeden artırma |
| F6d | Hızlı kılıç ince hedeflerin 100'de 36'sını kaçırdı | Düz süpürme, bıçağın dönüşünü görmüyor | Ara açılarda örtüşme testi | kaçan 36'dan 0'a | Dönen nesneyi düz çizgiyle süpürme |
| F5a | Çarpışma kodu 5200 satıra çıkmıştı | Her şekil çifti için ayrı kod yazılmış | Tek genel dışbükey yöntem, yalnızca ışın-üçgen özel | 5200 satırdan 1676'ya; hız benzer veya daha iyi | Çok özel durum yerine tek genel yöntemi ölçerek dene |
| F2-F5 | Testlerde sürücü çöktü, motor hatası sanıldı | Temiz kopya ve canlı klasör aynı `CARGO_TARGET_DIR`'i paylaştı, yarım shader karıştı | Her kopyaya ayrı derleme klasörü | ayrı klasörde 60 tekrar hatasız | Çökmede önce derlenen dosyaların aynı kaynaktan geldiğini doğrula |
| F9 | Çökme testi hatayı yakalamıyordu | Süreç hep aynı anlarda öldürülüyordu | Geniş ve rastgele zaman aralığı | 300 öldürme, 300 açılan kayıt | Kayıt güvenliğini süreci öldürerek sına |
| F6b | Klip sonunda olay bazen kaçıyor veya iki kez geliyordu | Ondalık zaman toplanınca kayıyor | Oynatma saatini tam sayı tut | 100.000 rastgele adımda hatasız | Uzun süre toplanan zamanı ondalık tutma |
| F3a | Paket yükleme yavaştı | Sağlama toplamı bayt bayt hesaplanıyordu | 8 baytlık adımlarla hesapla | 32-36 ms, sonra 10-12 ms | Yüklemede her baytı gezen döngüyü ölç |
| F3a | Bozuk model dosyası okuyucuyu çökertebiliyordu | Hazır kütüphane tipleri doğru varsayıyor | Tip ve sınırı önce denetle, rastgele bozulmuş dosyayla sına | 120.000 denemede çökme yok | Dışarıdan gelen dosyaya güvenme |
| F9 | Perdesi değişen ses 5 kat pahalıydı | Her örnekte dallanma ve f64 konum | Sabit noktalı konum, dallanmasız iç döngü | 32 seste %1,8 çekirdek | Sıcak döngüden `if` çıkar |
| F2a | Üçgen sınırını ilk başta 25.000 sandık | Genel bir öneri kesin sınır gibi alındı | Gerçek kartta ölç | 100k üçgen: GPU ort. 1,1 ms, %1 kare 3,5 ms (Iris Xe, 427x240, 500 çağrı, ışık yok) | Bütçeyi öneriden değil hedef makinedeki ölçümden al |
| F2a | Silinen mesh'in belleği hâlâ çizilirken üzerine yazılabiliyordu | GPU iki kare geriden geliyor | Belleği GPU işi bitince yeniden kullan | - | GPU kaynağını silmek, GPU'nun işi bitince güvenlidir |
| F2a | CPU süresi bazı koşularda sıçradı | Aynı anda derleme yapan süreçler; kesin kanıt yok | Yükü raporla, boş makinede tekrar ölç | %1 kare 1,2-27 ms arası oynadı | Ölçümle birlikte makine yükünü yaz |
| F6a | Ara sahne başlarken basılan tuş yanlışlıkla etkileşim başlattı | Kontrol kilidi aynı adımda henüz çalışmamıştı | Sahnenin ilk adımına kadar etkileşimi kapat | - | Kontrol kilidini sahneyi başlatan kod koysun |
| F6a | Kayıttan dönünce sonuç kesintisiz oynanıştan farklı çıktı | Altyazı saati yalnızca yazı görünürken kaydediliyordu | Zaman durumunu her zaman kaydet | - | Kayıt testini "ortada kaydet, sonuç aynı mı" diye yap |
| F6 | Yalnızca dokümanla çalışan ajan 3 denemede derledi | Modül adı, alan adları ve dönüş tipi dokümanda yoktu | Tip ve alanları doküman sayfasına yaz | 3 deneme | Her doküman sayfası modül yolunu, tip alanlarını ve hata tipini içersin |
| F6 | Geçersiz ağırlık bütün iskeleti bozdu | `clamp` NaN'ı olduğu gibi bırakır | Sınırlamadan sonra `max(0.0)` | - | Ondalık girdide `clamp`'e güvenme, NaN'ı ayrıca sına |
| F5 | Uzun kutu kuleleri sallanıp kaydı | Sürtünme, iç içe geçme düzeltmesine de tepki verdi | Sürtünmeyi yalnızca ikinci çözücü geçişinde uygula | 60 s'de 0,4 mm | Kule, yığın ve uyku sahnesini her çözücü değişikliğinde koş |
| F5 | Duran cisim grupları hiç uyumadı | Birbirlerini uyandırıyorlardı | Yalnızca gerçekten hareket eden cisim uyandırır | uyuyan 128 cisim ~17 µs | Uyku testini tek cisimle değil grupla yap |
| F5 | Karakter 1 tonluk sandığı itti | Cismine hız verilince kuvveti sınırsız oldu | Karakter cismini yerine koy, itmeyi sınırlı darbeyle yap | - | Kinematik cismin kuvvetini açıkça sınırla |
| F6 | NPC konuşurken animasyon bitince yürüyüp gitti | Kesinti iç içe gelince dönülecek durum tek yerde tutuluyordu | Konuşma hedefini ayrı sakla | - | Durum makinesinde kesinti içinde kesintiyi test et |
| F4 | Pişmiş ışıkta parlak lekeler | Küçük parlak lamba gövdesi rastgele ışınla nadiren bulunuyor | Işık yayan yüzeyi doğrudan örnekle, aynı enerjiyi iki kez ekleme | 974 aşırı örnek, hepsi aynı malzeme | Lekeyi filtreyle gizleme; önce hangi malzemeden geldiğini say |
| F1 | Aşırı büyük kare süresi toplama taşmasına yol açtı | Sınırlama, önceki kalanı hesaba katmıyordu | Taşmayı toplamdan önce sınırla, uç değerle sına | - | "Pratikte olmaz" denilen uç değeri de test et |
| F1 | Kaydedilen girdi geri açılamadı | İki sonlu sayının toplamı sonsuz oldu, JSON bunu `null` yazdı | Oyun durumuna yalnızca sonlu sayı girsin | - | Girdiyi sınırda bir kez temizle, her kullananda değil |
| F1 | Kodu yazanın testleri geçti, bağımsız test 3 hata buldu | Yazan kişi kendi varsayımını sınıyor | Testi başka ajana yazdır | 46 geçen teste rağmen 3 hata | Kritik parçayı yazan ajan tek başına onaylamasın |
| F1 | Olay kuyruğu adım sonunda silinince bazı sistemler olayı kaçırıyor | Üretici, erken çalışan aboneden sonra gelebilir | Her abone kendi okuma konumunu tutar; herkes okuyunca yer boşalır | - | Olayı herkes görmeden silme |
| F1 | Release derlemesi iki ajan çalışırken 6 dakika | Tam LTO + ortak `target` kilidi | Günlük işte `thin` LTO, pakette `dist` profili, ajan başına ayrı `CARGO_TARGET_DIR` | temizden 86 s, artımlı 23 s | Hızlı deneme derlemesi ile yayın derlemesini ayır |
| F1 | Arena hizası yanlış olabilir | Tamponun başlangıç adresi hizalı olmak zorunda değil | Konumu değil gerçek adresi hizala | - | Bellek ayırıcıyı Miri ile sına |
| F0 | Bellek sayacı 0 gösterse de sürücü bellek ayırabilir | Rust sayacı yalnızca Rust heap'ini görür | Raporda ölçüm kapsamını yaz | - | Bir ölçümün neyi görmediğini sayıyla birlikte raporla |
| F0 | Tek koşuda en kötü kare 28,3 ms, sonraki 3 koşuda 16,7-17,7 ms | Tek seferlik sistem gürültüsü | En az 3 koşu, ortalama ve %1 kareye bak | - | Tek ölçüme göre karar verme; aykırı değeri gizleme |
| F0 | Wayland'da monitör hızı pencere açılırken bilinmiyor | Ekran pencereye sonradan atanıyor | Rapor anında yeniden sor | null / 60,03 Hz | Pencere bilgisini açılışta kesin sayma |

## 9. Teslim denetimi

F11'de tamamlanır.

- [ ] Kalan `[PLAN]` etiketi yok.
- [ ] Bölüm 2 komutları temiz kurulumda denendi.
- [ ] Bölüm 4 sayıları ölçümle güncellendi.
- [ ] Bölüm 8'de her fazdan kayıt var veya "ders yok" yazıldı.
- [ ] Motor sürümü ve depo adresi yazıldı.
- [ ] Temiz bağlamlı ajan bu dosyayla motoru çalıştırdı ve skill taslağı çıkardı.
