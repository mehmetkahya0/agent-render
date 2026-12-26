# agent-render (geçici ad)

Yapay zekâ agent'larının kısa komutlarla 3B sahne kurup Cycles ile render aldığı Windows programı. Arayüzü yoktur.
Her komut tek satır JSON yanıt verir. Sahne arka plandaki bir süreçte açık kalır; bu yüzden ilk render'dan sonraki
değişiklikler hızlıdır.

## Gerekenler

- Windows 10 veya 11, 64 bit
- NVIDIA RTX ekran kartı ve güncel sürücü (OptiX 9 için 570 veya üstü)

Blender, CUDA, Rust veya Visual C++ kurmak gerekmez. Klasörü yazma izni olan bir yere açın; kurulum yoktur.
Yalnız RTX 4050 Laptop ile denendi. RTX 20, 30 ve 50 serisi için gereken dosyalar pakettedir ama denenmedi.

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

Modelleme işlemleri (kesme, birleştirme, kenar yuvarlatma) yoktur. Hazır şekiller, `kind=mesh` ile verilen köşe ve
yüzler ve dışarıdan açılan modeller kullanılır.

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
