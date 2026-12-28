using System;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Media3D;
using System.Windows.Threading;
using System.Threading.Tasks;
using Map = System.Collections.Generic.Dictionary<string,object>;

partial class Studio {
    readonly PerspectiveCamera lens = new PerspectiveCamera();
    readonly ModelVisual3D model = new ModelVisual3D();
    readonly DispatcherTimer settle = new DispatcherTimer();
    Grid stage;
    Point3D pivot;
    Point last;
    Map homePose, selectedBounds;
    double yaw, pitch, distance, vertical, aspect=1.5;
    bool hasGeometry, moved, solidVisible, dragging, pan, rendering, closing;
    int generation, motionEpoch;
    bool tracing, motionFrame, motionPending;
    readonly System.Diagnostics.Stopwatch motionAge=new System.Diagnostics.Stopwatch();
    const double Rad = Math.PI / 180;
    static double Clamp(double d,double lo,double hi)=>Math.Max(lo,Math.Min(hi,d));
    static Point3D XYZ(object data){
        var a=(object[])data;
        return new Point3D(Convert.ToDouble(a[0]),Convert.ToDouble(a[1]),Convert.ToDouble(a[2]));
    }
    static double[] ArrayOf(Point3D p)=>new[]{p.X,p.Y,p.Z};
    Vector3D Outward=>new Vector3D(Math.Sin(yaw)*Math.Cos(pitch),Math.Sin(pitch),Math.Cos(yaw)*Math.Cos(pitch));
    void SetPose(Map args){
        args["eye"]=ArrayOf(pivot+distance*Outward);
        args["aim"]=ArrayOf(pivot);
        args["vfov"]=vertical;
    }
    void Home(){
        if(homePose==null)return;
        pivot=XYZ(homePose["aim"]);
        var delta=XYZ(homePose["eye"])-pivot;
        distance=Math.Max(.00001,delta.Length);
        yaw=Math.Atan2(delta.X,delta.Z);
        pitch=Math.Asin(Clamp(delta.Y/distance,-.9999999,.9999999));
        vertical=Clamp(Convert.ToDouble(homePose["vfov"]),.1,179);
        moved=false;
    }
    void FrameSelection(){
        if(!hasGeometry || target==null || selectedBounds==null){
            Status("Select a visible mesh or group to frame.");return;
        }
        var low=XYZ(selectedBounds["min"]);var extent=XYZ(selectedBounds["max"])-low;
        pivot=low+.5*extent;
        vertical=38;
        distance=Math.Max(.001,extent.Length*.56/Math.Sin(vertical*Rad*.5)/Math.Min(1,aspect));
        moved=true;DisplaySolid();
    }
    async Task ReloadGeometry(Map state){
        hasGeometry=false;
        Btn("KeepView").IsEnabled=false;
        homePose=state.ContainsKey("view")?state["view"] as Map:null;
        model.Content=null;
        if(homePose==null || Convert.ToInt32(state["object_count"])==0){moved=false;return;}
        if(!moved)Home();
        var path=Path.Combine(scratch,"geometry.glb");
        var original=warning;
        try{
            await Call("export",new {path});
            var geo=await Task.Run(()=>PreviewGeometry.Load(path));
            model.Content=geo;
            hasGeometry=geo.Children.Count>0;
            warning=original;
        }catch(Exception ex){
            warning="3D preview unavailable. Render is still available. "+ex.Message;
        }
    }
    void UpdateLens(){
        if(!hasGeometry)return;
        Btn("KeepView").IsEnabled=moved;
        if(int.TryParse(Box("W").Text,out var width) && int.TryParse(Box("H").Text,out var height) && width>0 && height>0)
            aspect=(double)width/height;
        var frame=Get<Grid>("LiveFrame");
        frame.Width=Math.Min(stage.ActualWidth,stage.ActualHeight*aspect);
        frame.Height=frame.Width/aspect;
        lens.Position=pivot+distance*Outward;
        lens.LookDirection=-Outward;
        lens.UpDirection=new Vector3D(0,1,0);
        lens.NearPlaneDistance=Math.Max(.000001,distance*.05);
        lens.FarPlaneDistance=distance*200;
        lens.FieldOfView=2*Math.Atan(aspect*Math.Tan(vertical*Rad/2))/Rad;
    }
    void CancelMotion(){
        motionEpoch++;
        motionPending=motionFrame=false;
    }
    void InvalidateLive(){
        CancelMotion();
        generation++;
        settle.Stop();
    }
    void ShowMotion(){
        if(Get<CheckBox>("Live").IsChecked!=true || Get<CheckBox>("Trace").IsChecked!=true){
            DisplaySolid();return;
        }
        // Display the geometry immediately. Once the first path-traced frame arrives,
        // keep it visible while the camera advances. Never queue every mouse event.
        if(!motionFrame && !solidVisible)DisplaySolid();
        generation++;
        UpdateLens();
        motionPending=true;
        motionAge.Restart();
        Schedule();
        _=TraceMotion();
    }
    async Task TraceMotion(){
        if(tracing || rendering || working || closing)return;
        tracing=true;
        try{
            while(motionPending && !working && !closing && motionAge.ElapsedMilliseconds<175){
                int epoch=motionEpoch;
                motionPending=false;
                int width=Int("W"),height=Int("H");
                double scale=Math.Min(1,448.0/Math.Max(width,height));
                var args=new Map{{"width",Math.Max(1,(int)Math.Round(width*scale))},
                    {"height",Math.Max(1,(int)Math.Round(height*scale))},{"preview",true},
                    {"samples",2},{"denoise",Get<CheckBox>("Denoise").IsChecked==true},
                    {"exposure",Number(Box("Exposure").Text)},{"transparent",Get<CheckBox>("Alpha").IsChecked==true},
                    {"out",Path.Combine(scratch,"motion.png")}};
                SetPose(args);
                var reply=await Call("render",args);
                if(epoch==motionEpoch && !closing && !working && motionAge.ElapsedMilliseconds<175){
                    ShowImage((string)reply["path"],"Live Cycles");
                    motionFrame=true;
                    Btn("Save").IsEnabled=false;
                    Label("Info").Text="Orbiting   ·   2 samples   ·   Release to refine";
                }
            }
        }catch(Exception e){
            if(!closing)Status("Motion preview: "+e.Message);
        }finally{tracing=false;}
    }
    void DisplaySolid(){
        if(!hasGeometry)return;
        InvalidateLive();
        Btn("Zoom").IsEnabled=false;
        if(!solidVisible){
            Fit(false);
            png=null;Btn("Save").IsEnabled=false;
            Get<Image>("Picture").Source=null;
            Get<ScrollViewer>("Viewport").Visibility=Visibility.Collapsed;
            Get<Border>("Empty").Visibility=Visibility.Collapsed;
            Get<Grid>("LiveFrame").Visibility=Visibility.Visible;
        }
        solidVisible=true;
        Label("Caption").Text="3D View";
        Label("Info").Text="Drag to orbit   ·   Shift + drag to pan   ·   Wheel to zoom   ·   F to frame";
        UpdateLens();
        Schedule();
    }
    void Schedule(){
        settle.Stop();
        if(!closing && !working && hasGeometry && Get<CheckBox>("Live").IsChecked==true)settle.Start();
    }
    bool Current(int id)=>!closing && !working && generation==id;
    async Task Refine(){
        settle.Stop();
        if(working || closing || !hasGeometry || Get<CheckBox>("Live").IsChecked!=true)return;
        if(rendering || tracing){Schedule();return;}
        CancelMotion();
        int id=generation;
        rendering=true;
        try{
            int width=Int("W"),height=Int("H"),samples=Int("Samples");
            var exposure=Number(Box("Exposure").Text);
            int prevWidth=0,prevSamples=0;
            foreach(int pass in new[]{0,1}){
                if(!Current(id))break;
                double ratio=Math.Min(1.0,(pass==0?512.0:1024.0)/Math.Max(width,height));
                int x=Math.Max(1,(int)Math.Round(width*ratio)),y=Math.Max(1,(int)Math.Round(height*ratio));
                int n=Math.Min(samples,pass==0?2:16);
                if(prevWidth==x && prevSamples==n)break;
                prevWidth=x;prevSamples=n;
                var request=new Map{{"preview",true},{"width",x},{"height",y},{"samples",n},
                    {"transparent",Get<CheckBox>("Alpha").IsChecked==true},{"denoise",Get<CheckBox>("Denoise").IsChecked==true},
                    {"exposure",exposure},{"out",Path.Combine(scratch,"live.png")}};
                if(moved)SetPose(request);
                Label("Caption").Text="Cycles   ·   Rendering…";
                var reply=await Call("render",request);
                if(!Current(id))break;
                ShowImage((string)reply["path"],"Live Cycles");
                Label("Info").Text=$"{x} × {y}   ·   {n} samples   ·   Drag to orbit   ·   Render for full resolution";
                Label("Device").Text=reply["device"].ToString();
                if(pass==0)await Task.Delay(240);
            }
        }catch(Exception e){
            if(Current(id)){Status("Live preview: "+e.Message); Label("Caption").Text="Preview paused";}
        }finally{rendering=false;}
    }
    void Move(double dx,double dy,bool translate){
        if(translate){
            double unit=2*distance*Math.Tan(vertical*Rad/2)/Math.Max(1,Get<Grid>("LiveFrame").Height);
            var right=new Vector3D(Math.Cos(yaw),0,-Math.Sin(yaw));
            var up=Vector3D.CrossProduct(Outward,right);
            pivot+=unit*(dy*up-dx*right);
        }else{
            yaw-=dx*.008;
            pitch=Clamp(pitch+dy*.008,-1.565,1.565);
        }
        moved=true;ShowMotion();
    }
    void Dolly(double delta){
        distance=Clamp(distance*Math.Pow(.84,delta/120.0),.00001,1e9);
        moved=true;ShowMotion();
    }
    void InitOrbit(){
        stage=Get<Grid>("Stage");
        var space=Get<Viewport3D>("Space");
        space.Camera=lens;

        var lights=new Model3DGroup();
        lights.Children.Add(new AmbientLight(Color.FromRgb(139,145,158)));
        lights.Children.Add(new DirectionalLight(Color.FromRgb(224,218,207),new Vector3D(.55,-1,-.67)));
        lights.Children.Add(new DirectionalLight(Color.FromRgb(124,159,186),new Vector3D(-.9,-.25,.5)));
        space.Children.Add(new ModelVisual3D{Content=lights});
        space.Children.Add(model);
        settle.Interval=TimeSpan.FromMilliseconds(175);
        settle.Tick+=async(s,e)=>await Refine();
        stage.SizeChanged+=(s,e)=>UpdateLens();
        stage.PreviewMouseDown+=(s,e)=>{
            if(working || !hasGeometry || zoom)return;
            if(e.ChangedButton!=MouseButton.Left && e.ChangedButton!=MouseButton.Middle && e.ChangedButton!=MouseButton.Right)return;
            stage.Focus();last=e.GetPosition(stage);pan=e.ChangedButton==MouseButton.Right||Keyboard.Modifiers.HasFlag(ModifierKeys.Shift);
            dragging=stage.CaptureMouse();stage.Cursor=pan?Cursors.SizeAll:Cursors.Hand;e.Handled=true;
        };
        stage.PreviewMouseMove+=(s,e)=>{
            if(!dragging || working)return;
            var next=e.GetPosition(stage);
            if(next!=last)Move(next.X-last.X,next.Y-last.Y,pan);
            last=next;e.Handled=true;
        };
        stage.LostMouseCapture+=(s,e)=>{dragging=false;stage.Cursor=null;};
        stage.PreviewMouseUp+=(s,e)=>{if(dragging){stage.ReleaseMouseCapture();e.Handled=true;}};
        stage.PreviewMouseWheel+=(s,e)=>{
            if(!working && hasGeometry && !zoom){Dolly(e.Delta);e.Handled=true;}
        };
        w.PreviewKeyDown+=(s,e)=>{
            if(Keyboard.FocusedElement is TextBox || Keyboard.Modifiers!=ModifierKeys.None)return;
            if(working || !hasGeometry)return;
            if(e.Key==Key.F){FrameSelection();e.Handled=true;}
            if(e.Key==Key.Home){Home();DisplaySolid();e.Handled=true;}
        };
        Bind("KeepView",KeepView);
        Btn("Frame").Click+=(s,e)=>FrameSelection();
        Btn("HomeView").Click+=(s,e)=>{Home();DisplaySolid();};
        Btn("Solid").Click+=(s,e)=>DisplaySolid();
        Get<CheckBox>("Live").Click+=(s,e)=>DisplaySolid();
        foreach(var name in new[]{"W","H","Exposure","Samples"})Box(name).TextChanged+=(s,e)=>{
            if(!working && hasGeometry){InvalidateLive();UpdateLens();Schedule();}
        };
        foreach(var name in new[]{"Denoise","Alpha","Trace"})Get<CheckBox>(name).Click+=(s,e)=>DisplaySolid();
        w.Closing+=(s,e)=>{if(!working){closing=true;InvalidateLive();}};
    }
    async Task KeepView(){
        if(!moved || !hasGeometry)return;
        var camera=await Call("create",new {kind="camera",name="Orbit",position=ArrayOf(pivot+distance*Outward),
            look_at=ArrayOf(pivot),fov=vertical});
        moved=false;
        await Refresh((string)camera["target"]);
        Dirty();
    }
    async Task TestOrbit(){
        if(!hasGeometry)throw new Exception("Missing 3D geometry: "+warning);
        Get<CheckBox>("Trace").IsChecked=false;
        var before=(await Call("status"))["active_camera"];
        Move(80,32,false);Dolly(-120);Move(12,8,true);
        settle.Stop();
        await Task.Delay(120);
        Capture("solid.png");
        Get<CheckBox>("Trace").IsChecked=true;
        for(int i=0;i<8;i++){
            Move(3,0,false);settle.Stop();await Task.Delay(42);
        }
        while(tracing)await Task.Delay(20);
        if(!File.Exists(Path.Combine(scratch,"motion.png")))throw new Exception("Motion pass failed");
        await Refine();
        if(png==null)throw new Exception("Missing Cycles preview: "+Label("Status").Text);
        File.WriteAllBytes(Path.Combine(root,"refined.png"),png);
        if(!Equals((await Call("status"))["active_camera"],before))throw new Exception("Orbit changed scene camera");
        await Task.Delay(120);
        Capture("live.png");
        await Run("Keep View",KeepView,true);
        if(!Equals((await Call("status"))["active_camera"],"Orbit"))throw new Exception("Camera not saved");
        settle.Stop();
    }
}
