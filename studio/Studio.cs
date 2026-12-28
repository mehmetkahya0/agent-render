using System;
using System.IO;
using System.Text;
using System.Linq;
using System.Diagnostics;
using System.Collections.Generic;
using System.Globalization;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Microsoft.Win32;
using Map = System.Collections.Generic.Dictionary<string,object>;

partial class Studio {
    readonly string root = AppDomain.CurrentDomain.BaseDirectory;
    readonly Window w;
    readonly JavaScriptSerializer json = new JavaScriptSerializer { MaxJsonLength = 64000000 };
    readonly string scratch = Path.Combine(Path.GetTempPath(),"AgentRender-"+Guid.NewGuid().ToString("N"));
    readonly List<string> names = new List<string>();
    readonly List<Action<Map>> editors = new List<Action<Map>>();
    string target, warning;
    bool working, zoom;
    byte[] png;
    T Get<T>(string n) where T:class => (T)w.FindName(n);
    TextBlock Label(string n) => Get<TextBlock>(n);
    Button Btn(string n) => Get<Button>(n);
    TextBox Box(string n) => Get<TextBox>(n);
    ListBox List => Get<ListBox>("Objects");
    void Status(string s){ Label("Status").Text=s; Label("Status").ToolTip=s; }
    bool Confirm(string s) => MessageBox.Show(w,s,"Agent Render Studio",MessageBoxButton.YesNo,MessageBoxImage.Question,MessageBoxResult.No)==MessageBoxResult.Yes;

    async Task<Map> Call(string cmd, object args=null){
        var body=json.Serialize(args??new {});
        string response=await Task.Run(()=>{
            var start=new ProcessStartInfo(Path.Combine(root,"agent-render.exe"),cmd+" -"){
                WorkingDirectory=root, UseShellExecute=false, CreateNoWindow=true,
                RedirectStandardInput=true, RedirectStandardOutput=true, StandardOutputEncoding=Encoding.UTF8
            };
            using(var p=Process.Start(start)){
                byte[] bytes=Encoding.UTF8.GetBytes(body);
                p.StandardInput.BaseStream.Write(bytes,0,bytes.Length);
                p.StandardInput.Close();
                string text=p.StandardOutput.ReadToEnd();
                p.WaitForExit();
                if(text.Length==0) throw new Exception("The renderer did not respond. Exit code "+p.ExitCode);
                return text;
            }
        });
        var reply=(Map)json.DeserializeObject(response);
        if(!(bool)reply["ok"])throw new Exception((string)((Map)reply["error"])["message"]);
        var notes=(object[])reply["warnings"];
        if(notes.Length>0) warning=string.Join("\n",notes.Cast<Map>().Select(n=>(string)n["message"]));
        return (Map)reply["result"];
    }

    async Task Run(string message,Func<Task> action,bool test=false){
        if(working)return;
        InvalidateLive();
        working=true;
        warning=null;
        Get<Grid>("Work").IsEnabled=false;
        Get<ProgressBar>("BusyBar").IsIndeterminate=true;
        Status(message);
        try{
            await action();
            Status(warning==null?"Ready":"⚠  "+warning);
        } catch(Exception e){
            Status("Error · "+e.Message);
            if(test)throw;
            MessageBox.Show(w,e.Message,"Could not complete the action",MessageBoxButton.OK,MessageBoxImage.Warning);
        }finally{
            working=false;
            if(solidVisible)Schedule();
            Get<Grid>("Work").IsEnabled=true;
            Get<ProgressBar>("BusyBar").IsIndeterminate=false;
        }
    }

    void Filter(){
        string query=Box("Search").Text;
        List.ItemsSource=names.Where(s=>s.IndexOf(query,StringComparison.CurrentCultureIgnoreCase)>=0).ToList();
        if(target!=null && List.Items.Contains(target))List.SelectedItem=target;
    }
    async Task Refresh(string select=null){
        var state=await Call("status");
        Btn("Restore").IsEnabled=(bool)state["has_checkpoint"];
        Label("Device").Text=state["device"].ToString();
        names.Clear();
        Map page;
        do {
            page=await Call("inspect",new {limit=1000,offset=names.Count});
            var items=(object[])page["items"];
            if(items.Length==0)break;
            names.AddRange(items.Cast<Map>().Select(i=>(string)i["name"]));
        }while(names.Count<Convert.ToInt32(page["total"]));
        Label("Count").Text="Scene  ·  "+names.Count;
        target=select!=null && names.Contains(select)? select : names.FirstOrDefault();
        Box("Search").Clear();
        Filter();
        if(target!=null)List.ScrollIntoView(target);
        await Inspect(target);
        await ReloadGeometry(state);
    }
    static double Number(string s){
        if(!double.TryParse(s.Replace(',','.'),NumberStyles.Float,CultureInfo.InvariantCulture,out var d)||double.IsNaN(d)||double.IsInfinity(d))
            throw new Exception("Enter a valid number.");
        return d;
    }
    int Int(string id){
        if(!int.TryParse(Box(id).Text,out int n)||n<=0)throw new Exception("Width, height and samples must be positive whole numbers.");
        return n;
    }
    void Field(Map src,string key,string title){
        if(!src.ContainsKey(key))return;
        var panel=Get<StackPanel>("Fields");
        panel.Children.Add(new TextBlock{Text=title,Style=(Style)w.FindResource("Label")});
        object[] vals=src[key] as object[] ?? new[]{src[key]};
        var row=new System.Windows.Controls.Primitives.UniformGrid{Columns=vals.Length};
        var texts=vals.Select(v=>Convert.ToString(v,CultureInfo.InvariantCulture)).ToArray();
        var inputs=texts.Select(v=>new TextBox{Text=v,Margin=new Thickness(0,0,3,0)}).ToArray();
        foreach(var input in inputs) row.Children.Add(input);
        panel.Children.Add(row);
        if(key=="color"){
            int Byte(double v)=>(int)Math.Round(255*Math.Min(1, v<=0.0031308 ? 12.92*v : 1.055*Math.Pow(v,1/2.4)-.055));
            double Linear(double v)=>v<=.04045 ? v/12.92 : Math.Pow((v+.055)/1.055,2.4);
            var rgb=texts.Select(v=>Byte(Math.Max(0,Number(v)))).ToArray();
            var chip=new Border{Width=52,Height=15,CornerRadius=new CornerRadius(3),Margin=new Thickness(0,0,10,0)};
            var content=new StackPanel{Orientation=Orientation.Horizontal};
            content.Children.Add(chip); content.Children.Add(new TextBlock{Text="Choose Color"});
            var pick=new Button{Content=content,Margin=new Thickness(0,5,3,0),Padding=new Thickness(6)};
            chip.Background=new SolidColorBrush(Color.FromRgb((byte)rgb[0],(byte)rgb[1],(byte)rgb[2]));
            pick.Click+=(s,e)=>{
                using(var dialog=new System.Windows.Forms.ColorDialog{FullOpen=true,Color=System.Drawing.Color.FromArgb(rgb[0],rgb[1],rgb[2])}){
                    if(dialog.ShowDialog()!=System.Windows.Forms.DialogResult.OK)return;
                    var c=dialog.Color;
                    chip.Background=new SolidColorBrush(Color.FromRgb(c.R,c.G,c.B));
                    rgb=new int[]{c.R,c.G,c.B};
                    for(int i=0;i<3;i++)inputs[i].Text=Linear(rgb[i]/255.0).ToString("0.######",CultureInfo.InvariantCulture);
                }
            };
            panel.Children.Add(pick);
        }
        editors.Add(changes=>{
            if(!inputs.Select(b=>b.Text).SequenceEqual(texts)){
                var nums=inputs.Select(b=>Number(b.Text)).ToArray();
                changes[key]=nums.Length==1?(object)nums[0]:nums;
            }
        });
    }
    async Task Inspect(string name){
        target=name;
        editors.Clear(); Get<StackPanel>("Fields").Children.Clear();
        Label("Selected").Text=name??"Select an object";
        Btn("Apply").IsEnabled=Btn("Delete").IsEnabled=false;
        if(name==null)return;
        var item=await Call("inspect",new {target=name});
        selectedBounds=item.ContainsKey("bounds") ? item["bounds"] as Map : null;
        Field(item,"position","Position  ·  X   Y   Z");
        Field(item,"rotation","Rotation  ·  degrees");
        Field(item,"scale","Scale");
        Field(item,"fov","Field of view");
        Field(item,"power","Light power");
        Field(item,"color","Light color  ·  linear RGB");
        if(item.ContainsKey("materials") && ((object[])item["materials"]).Length==1){
            var m=await Call("inspect",new {material=((object[])item["materials"])[0]});
            Field(m,"color","Color  ·  linear RGB");
            Field(m,"metallic","Metallic");
            Field(m,"roughness","Roughness");
        }
        Btn("Apply").IsEnabled=Btn("Delete").IsEnabled=true;
    }
    void Fit(bool actual){
        zoom=actual;
        var view=Get<ScrollViewer>("Viewport");
        view.HorizontalScrollBarVisibility=view.VerticalScrollBarVisibility=actual?ScrollBarVisibility.Auto:ScrollBarVisibility.Disabled;
        Get<Image>("Picture").Stretch=actual?Stretch.None:Stretch.Uniform;
        Btn("Zoom").Content=actual?"Fit":"1:1";
    }
    void ShowImage(string path,string caption,bool example=false){
        var bytes=File.ReadAllBytes(path);
        var image=new BitmapImage();
        using(var stream=new MemoryStream(bytes)){
            image.BeginInit();image.CacheOption=BitmapCacheOption.OnLoad;image.StreamSource=stream;image.EndInit();image.Freeze();
        }
        solidVisible=false;
        Get<Grid>("LiveFrame").Visibility=Visibility.Collapsed;
        Get<ScrollViewer>("Viewport").Visibility=Visibility.Visible;
        png=example?null:bytes;
        Get<Image>("Picture").Source=image;
        Label("Caption").Text=caption;
        Btn("Zoom").IsEnabled=Btn("Save").IsEnabled=!example;
        Get<Border>("Empty").Visibility=Visibility.Collapsed;
        Label("Info").Text=example?"Click Sample Scene to load and edit the model.":image.PixelWidth+" × "+image.PixelHeight+" px";
        Fit(false);
    }
    void Dirty(){
        if(hasGeometry){DisplaySolid();return;}
        Get<Grid>("LiveFrame").Visibility=Visibility.Collapsed;
        solidVisible=false;
        png=null;Btn("Zoom").IsEnabled=Btn("Save").IsEnabled=false;
        Label("Caption").Text="Preview";
        Get<Image>("Picture").Source=null;
        Get<Border>("Empty").Visibility=Visibility.Visible;
        Label("Hint").Text=names.Count>0?"Click Render to update the preview.":"Open a scene or add an object.";
        Label("Info").Text="";
    }
    async Task Render(bool views=false){
        var a=new Map{{"width",Int("W")},{"height",Int("H")},{"samples",Int("Samples")},{"exposure",Number(Box("Exposure").Text)},{"out",Path.Combine(scratch,"render.png")}};
        if(!views){
            if(moved && hasGeometry)SetPose(a);
            a["transparent"]=Get<CheckBox>("Alpha").IsChecked==true;
            a["denoise"]=Get<CheckBox>("Denoise").IsChecked==true;
        }
        var result=await Call(views?"views":"render",a);
        ShowImage((string)result["path"],views?"Four Views":"Camera");
        object ms=result["ms"];
        if(ms is Map timing)ms=timing["total"];
        Label("Info").Text+="     /     "+a["samples"]+" samples     /     "+ms+" ms";
        if(result.ContainsKey("device"))Label("Device").Text=result["device"].ToString();
    }
    async Task Demo(){
        var plan=(Map)json.DeserializeObject(File.ReadAllText(Path.Combine(root,"examples","camera.json")));
        var steps=(object[])plan["steps"];
        ((Map)((Map)steps.Last())["args"])["out"]=Path.Combine(scratch,"demo.png");
        var result=await Call("batch",plan);
        ShowImage((string)result["path"],"Sample Scene");
        moved=false;
        Box("W").Text="1440";Box("H").Text="960";
        await Refresh("shell");
    }
    void Bind(string id,Func<Task> f)=>Btn(id).Click+=async(s,e)=>await Run(Btn(id).Content+" …",f);
    Studio(bool test){
        using(var stream=typeof(Studio).Assembly.GetManifestResourceStream("Main.xaml"))w=(Window)XamlReader.Load(stream);
        w.Width=Math.Min(w.Width,SystemParameters.WorkArea.Width);
        w.Height=Math.Min(w.Height,SystemParameters.WorkArea.Height);
        InitOrbit();
        w.Closing+=(s,e)=>{if(working)e.Cancel=true;else InvalidateLive();};
        w.Closed+=(s,e)=>{try{foreach(var n in new[]{"demo.png","render.png","live.png","motion.png","geometry.glb"})File.Delete(Path.Combine(scratch,n));Directory.Delete(scratch);}catch(IOException){}};
        List.SelectionChanged+=async(s,e)=>{
            if(!working && List.SelectedItem is string n) await Run("Loading properties…",()=>Inspect(n));
        };
        Box("Search").TextChanged+=(s,e)=>Filter();
        Btn("Zoom").Click+=(s,e)=>{if(png!=null){InvalidateLive();Fit(!zoom);}};
        Bind("Render",()=>Render());Bind("Views",()=>Render(true));
        Bind("Refresh",async()=>{await Refresh(target);Dirty();});
        Bind("Checkpoint",async()=>{await Call("checkpoint");Btn("Restore").IsEnabled=true;});
        Bind("Restore",async()=>{if(Confirm("Replace the current scene with the last checkpoint? Unsaved changes will be lost.")){await Call("restore");moved=false;await Refresh();Dirty();}});
        Bind("New",async()=>{if(Confirm("Clear the current scene? Unsaved changes will be lost.")){await Call("reset",new{confirm=true});await Refresh();Dirty();}});
        Bind("Demo",async()=>{if(Confirm("Replace the current scene with the sample scene? Unsaved changes will be lost."))await Demo();});
        Bind("Open",async()=>{
            var d=new OpenFileDialog{Filter="3D scene|*.glb;*.gltf"};
            if(d.ShowDialog(w)==true && Confirm("Replace the current scene with the selected file? Unsaved changes will be lost.")){
                await Call("open",new{path=d.FileName});moved=false;await Refresh();Dirty();
            }
        });
        Bind("Export",async()=>{
            var d=new SaveFileDialog{Filter="GLB|*.glb",FileName="scene.glb"};
            if(d.ShowDialog(w)==true)await Call("export",new{path=d.FileName});
        });
        Bind("Save",()=>{
            var d=new SaveFileDialog{Filter="PNG|*.png",FileName="render.png"};
            if(d.ShowDialog(w)==true)File.WriteAllBytes(d.FileName,png);
            return Task.CompletedTask;
        });
        Bind("Delete",async()=>{if(Confirm("Delete “"+target+"”?")){await Call("remove",new{target});await Refresh();Dirty();}});
        Bind("Apply",async()=>{
            var props=new Map{{"target",target}};
            editors.ForEach(edit=>edit(props));
            if(props.Count>1){await Call("set",props);await Refresh(target);Dirty();}
        });
        var menu=new ContextMenu();
        foreach(string pair in new[]{"Cube:cube","Sphere:sphere","Cylinder:cylinder","Cone:cone","Torus:torus","Plane:plane","Area Light:area_light","Camera:camera"}){
            var kind=pair.Split(':')[1];
            var entry=new MenuItem{Header=pair.Split(':')[0]};
            entry.Click+=async(s,e)=>await Run("Adding object…",async()=>{
                var a=new Map{{"kind",kind}};
                if(kind=="area_light"||kind=="camera"){a["position"]=new[]{2,2,4};a["look_at"]=new[]{0,0,0};}
                var r=await Call("create",a);await Refresh((string)r["target"]);Dirty();
            });
            menu.Items.Add(entry);
        }
        Btn("Add").Click+=(s,e)=>{menu.PlacementTarget=Btn("Add");menu.IsOpen=true;};
        var timer=new System.Windows.Threading.DispatcherTimer{Interval=TimeSpan.FromMinutes(2)};
        timer.Tick+=async(s,e)=>{
            if(working)return;
            try{await Call("status");}catch(Exception ex){Status(ex.Message);}
        };
        w.Closed+=(s,e)=>timer.Stop();
        w.Loaded+=async(s,e)=>{
            if(!test)timer.Start();
            try{
                await Run("Loading scene…",async()=>{
                    Directory.CreateDirectory(scratch);
                    await Refresh();Dirty();
                    if(names.Count==0)ShowImage(Path.Combine(root,"examples","preview.png"),"Sample Preview",true);
                    if(test)await Demo();
                },test);
                if(test){
                    await Task.Delay(350);
                    Capture();
                    await TestOrbit();
                    await Run("Test",async()=>{await Render();await Render(true);},true);
                    File.WriteAllText(Path.Combine(root,"studio-ok.txt"),names.Count.ToString());
                    await Call("stop"); w.Close();
                }
            }catch(Exception ex){File.WriteAllText(Path.Combine(root,"studio-error.txt"),ex.ToString());Environment.Exit(1);}
        };
    }
    void Capture(string file="studio.png"){
        var t=new RenderTargetBitmap((int)w.ActualWidth,(int)w.ActualHeight,96,96,PixelFormats.Pbgra32);
        t.Render(w);
        var encoder=new PngBitmapEncoder();encoder.Frames.Add(BitmapFrame.Create(t));
        using(var f=File.Create(Path.Combine(root,file)))encoder.Save(f);
    }
    [STAThread] public static void Main(string[] args){
        bool test=args.Contains("--self-test");
        if(test)Environment.SetEnvironmentVariable("AGENT_RENDER_SESSION","studio-test-"+Guid.NewGuid().ToString("N"));
        CultureInfo.DefaultThreadCurrentUICulture = CultureInfo.GetCultureInfo("en-US");
        var app=new Application();
        try{app.Run(new Studio(test).w);}
        catch(Exception ex){if(test)throw;MessageBox.Show(ex.Message,"Agent Render Studio");}
    }
}
