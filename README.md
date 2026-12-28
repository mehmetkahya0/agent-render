# agent-render 1.0.0

Yapay zekâ agent'larının kısa komutlarla 3B sahne kurup Cycles ile render aldığı Windows programı. İsterseniz Türkçe masaüstü arayüzünü de kullanabilirsiniz.
Her komut tek satır JSON yanıt verir. Sahne arka plandaki bir süreçte açık kalır; bu yüzden ilk render'dan sonraki
değişiklikler hızlıdır.

## Agent Render Studio

ZIP'in tamamını yazılabilir bir klasöre çıkarın ve **Agent Render Studio.exe** dosyasına çift tıklayın. Motor için agent-render.exe aynı klasörde kalmalı. Studio, Windows'un .NET Framework 4.8 bileşenini kullanır.

1. **Örnek sahne** ile fotoğraf makinesini yükleyin veya **Sahne aç** ile bir GLB ya da glTF seçin. Başlangıçta boş sahnede görünen fotoğraf yalnızca örnek görüntüdür.
2. Sol listeden bir nesne seçin. Konum, açı, ölçek ve malzeme değerlerini değiştirip **Değişiklikleri uygula** düğmesine basın. Renk seçici tek malzemeli nesnelerde görünür.
3. **Render al** veya **Dört açı** ile görüntüyü yenileyin. **PNG kaydet** görüntüyü, **GLB kaydet** sahneyi saklar. Önizleme gerçek zamanlı değildir.
4. Aynı klasördeki CLI ve MCP varsayılan oturumu paylaşır. Harici değişiklikleri görmek için sahne listesinin yanındaki ↻ düğmesini kullanın. Pencere açıkken varsayılan oturum canlı tutulur. Kapatmadan önce sahnenizi kaydedin.

Studio derlemesi .NET 8 SDK ile scripts/build-studio.ps1 üzerinden yapılır. scripts/package.ps1 arayüzü de pakete ekler.

## Gerekenler

- Windows 10 veya 11, 64 bit
- Önerilen donanım NVIDIA RTX ve güncel sürücü (OptiX 9 için 570 veya üstü)

Blender, CUDA, Rust veya Visual C++ kurmak gerekmez. Klasörü yazma izni olan bir yere açın; kurulum yoktur.
RTX 4050 Laptop ve i7-12650H işlemcide denendi. RTX 20, 30 ve 50 serisi için gereken dosyalar pakettedir ama denenmedi.

## İlk render

PowerShell'i bu klasörde açın:

```powershell
.\agent-render.exe create kind=plane name=zemin "size=[6,6]" color=#808890
.\agent-render.exe create kind=sphere name=top radius=0.5 "position=[0,0.5,0]" color=#c03020 roughness=0.2
.\agent-render.exe create kind=camera name=kamera "position=[2,1.5,3]" "look_at=[0,0.4,0]" fov=35
.\agent-render.exe render out=C:\render\ilk.png
```

Işık eklenmezse hazır stüdyo ışığı, kamera eklenmezse sahneyi kadraja alan bir kamera kullanılır.
İlk render sürücünün hazırlığı yüzünden uzun sürebilir.

## Komutlar

Bütün alanlar için: `.\agent-render.exe help`

| Komut | İşi | Örnek |
|---|---|---|
| `open` | `.glb` veya `.gltf` açar, bellekteki sahnenin yerine geçer | `open path=C:\sahne\ev.glb` |
| `create` | Nesne, ışık veya kamera ekler | `create kind=point_light name=lamba "position=[1,2,1]" power=200` |
| `set` | Nesneyi, ışığı, kamerayı, ortamı veya malzemeyi değiştirir | `set target=top "position=[1,0.5,0]" color=#2050c0` |
| `render` | PNG render alır | `render quality=final width=1920 height=1080 out=C:\render\son.png` |
| `views` | Ön, sağ, üst ve perspektif tek görüntüde | `views target=top out=C:\render\yonler.png` |
| `diff` | İki görüntü arasında ne değiştiğini ve yerini verir | `diff a=C:\render\a.png b=C:\render\b.png out=C:\render\fark.png` |
| `inspect` | Bir nesnenin veya malzemenin değerleri; hedefsiz çağrıda nesne listesi | `inspect target=top` |
| `export` | Sahneyi dokularıyla `.glb` yazar | `export path=C:\sahne\yeni.glb` |
| `status` | Sahnenin ve sürecin özeti | `status` |
| `stop` | Arka plan sürecini kapatır | `stop` |

- Birim metre ve derece, yukarı yön Y. Kamera ve ışıklar -Z yönüne bakar.
- `-` alanları stdin'den tek JSON nesnesi olarak okur:
  `'{"target":"top","position":[0,1,0]}' | .\agent-render.exe set -`
- `quality=draft` (varsayılan) 32 örnek ve gürültü temizleme; `final` gürültü eşiğine kadar render alır.
- Render yanıtı ışık yokluğunu, kadraj dışı nesneyi, eksik dokuyu, siyah ve patlamış görüntüyü uyarı olarak bildirir.
- `export` glTF'te karşılığı olmayan bilgileri (alan ışığı, alan derinliği, ortam, gizli nesne) dosyaya ek bilgi olarak
  yazar; başka programlar bunları görmez.
- `stop` veya 10 dakika boşta kalma sahneyi bellekten siler. Saklamak için önce `export` kullanın.

## 1.0 ile modelleme ve sahne yönetimi

Paketi açtığınız klasörde PowerShell ile şu örneği çalıştırabilirsiniz. Ayrı bir oturumda 334 adımlık fotoğraf makinesi modelini oluşturur. Örnek, o oturumdaki sahneyi sıfırlar ve aynı adlı çıktıları yeniler.

```powershell
$env:AGENT_RENDER_SESSION = 'kamera-demo'
.\agent-render.exe doctor
.\agent-render.exe batch '@examples\kamera.json'
.\agent-render.exe export path=kamera.glb
.\agent-render.exe stop
Remove-Item Env:AGENT_RENDER_SESSION
```

![Örnek render](examples/onizleme.png)

- [Modelleme](docs/modeling.md) ile katı cisimleri kesin, birleştirin veya kesişimlerini alın. Kutu ve silindir oluştururken bevel ile kenarları yuvarlayın. Grup için `create kind=group`, alt öğeler için `parent`, çoğaltmak ve silmek için `copy` ve `remove` kullanın.
- [Blender aktarımı](docs/aktarim.md) için isteğe bağlı eklenti paketin blender klasöründe. Prosedürel malzemelerin tamamı glTF ile taşınamaz.
- [İstemci kılavuzu](docs/istemci.md) oturumları, komutları ve hataları açıklar. `schema` JSON şemalarını verir.
- `checkpoint` tek bir geri dönüş noktası tutar. `restore` bu noktaya döner. `reset confirm=true` sahneyi boşaltır. Bu iki işlem render geçmişini temizler. Süreç kapanınca kontrol noktası da silinir. Kalıcı kayıt için GLB kullanın.
- `batch` içindeki steps dizisi 1–512 adım alır. Hata halinde sahne geri yüklenir, daha önce yazılan dosyalar kalır. Büyük sahnelerde ek bellek kullanımını önlemek için rollback=false ile önceki adımları koruyabilirsiniz. compact=true yalnız son adımın sonucunu döndürür.
- `render transparent=true` saydam arka planlı PNG üretir. `diff` içindeki psnr_rgb_db ham RGB karşılaştırmasıdır. RGB birebir aynıysa değer null olur.
- `doctor` seçilen cihazı gösterir. Otomatik sıra OptiX, CUDA, CPU şeklindedir. Cihaz başlatılamazsa sahneyi kaydedip stop çalıştırın ve PowerShell'de `$env:AGENT_RENDER_DEVICE='cpu'` ayarlayın. Diğer seçenekler auto, optix ve cuda.

## MCP olarak kullanma

`agent-render.exe mcp` aynı komutları stdio üzerinden sunar. `render`, `views` ve `diff` görüntüyü de döndürür;
istenmezse `show=false`. Aşağıdaki yolları kendi klasörünüzle değiştirin.

Claude Code:

```powershell
claude mcp add agent-render -- "C:\agent-render\agent-render.exe" mcp
```

Claude Desktop, `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "agent-render": { "command": "C:\\agent-render\\agent-render.exe", "args": ["mcp"] }
  }
}
```

Codex, `~/.codex/config.toml`:

```toml
[mcp_servers.agent-render]
command = 'C:\agent-render\agent-render.exe'
args = ["mcp"]
tool_timeout_sec = 300
```

## Dosyalar

- `data\`: ilk komutta oluşur; son render'lar, açılan dokular, önbellek ve `daemon.log`. Silinmesi yalnız bunları siler.
- Başka bir veri klasörü için komuttan önce `AGENT_RENDER_DATA` ortam değişkenini verin. Her veri klasörünün ayrı bir
  sahnesi olur.
- Renk: yerleşik AgX, Blender 5.3'ün AgX görünümüne uydurulmuş bir formüldür. Kendi OpenColorIO dosyanızı kullanmak
  için `data\settings.json` içine `{"ocio_config": "C:\\yol\\config.ocio"}` yazıp `stop` çalıştırın.
- Lisanslar: `NOTICE.md` ve `license\`.

## Kaynaktan derleme

Yalnız geliştiriciler için; `D:\agent-render` altındaki araçları kullanır.

- `scripts\install.ps1`: köprüyü ve programı derler, `dist\` klasörünü hazırlar.
- `scripts\build-kernels.ps1`: bütün RTX kuşakları için CUDA dosyalarını derler.
- `scripts\package.ps1`: taşınabilir klasörü ve zip dosyasını hazırlar.
- `bridge\` Cycles 5.3.0 üzerindeki C arayüzü; `crates\scene` glTF, şekiller ve renk; `crates\engine` komutlar;
  `crates\cli` program, arka plan süreci ve MCP; `tests\` hız, dayanıklılık, Blender karşılaştırması ve MCP testleri.
