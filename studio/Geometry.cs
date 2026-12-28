using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Media.Media3D;
using Map = System.Collections.Generic.Dictionary<string,object>;

/// Reads the embedded, indexed triangle snapshots emitted by scene::export.
/// The engine handles external file formats and assets. This path never follows URIs.
static class PreviewGeometry {
    public static Model3DGroup Load(string glbPath){
        return new Snapshot(File.ReadAllBytes(glbPath)).Build();
    }

    static int Int(Map o,string key,int fallback=0) =>
        o.TryGetValue(key,out var v)?Convert.ToInt32(v):fallback;
    static double Num(Map o,string key,double fallback=0) =>
        o.TryGetValue(key,out var v)?Convert.ToDouble(v):fallback;
    static object[] List(Map o,string key) =>
        o.TryGetValue(key,out var v)?(object[])v:Array.Empty<object>();
    static readonly Map empty = new Map();
    static Map Obj(Map o,string key) => o.TryGetValue(key,out var v)?(Map)v:empty;
    static double At(object[] a,int i,double fallback=0) =>
        i<a.Length?Convert.ToDouble(a[i]):fallback;
    static InvalidDataException Invalid()=>new InvalidDataException("Invalid viewport snapshot.");

    // Export stores packed float attributes and 32-bit indices. Also accept 16-bit
    // indices and normalized 16-bit UVs for testing and constant fallback layers.
    struct Channel {
        readonly byte[] data;
        readonly int start, stride;
        readonly bool small;
        public readonly int Count;
        public Channel(byte[] data,int bin,Map view,Map accessor,int width){
            this.data=data;
            int type=Int(accessor,"componentType");
            small=type==5123;
            if(!small && type!=(width==1?5125:5126)) throw Invalid();
            start=checked(bin+Int(view,"byteOffset")+Int(accessor,"byteOffset"));
            Count=Int(accessor,"count");
            int bytes=width*(small?2:4);
            stride=Int(view,"byteStride",bytes);
            if(Count<1 || start<bin || stride<bytes || start+(Count-1L)*stride+bytes>data.Length)throw Invalid();
        }
        public int Index(int i) => small?BitConverter.ToUInt16(data,start+i*stride):BitConverter.ToInt32(data,start+i*stride);
        public Point3D XYZ(int i){
            int p=start+i*stride;
            return new Point3D(BitConverter.ToSingle(data,p),BitConverter.ToSingle(data,p+4),BitConverter.ToSingle(data,p+8));
        }
        public Point UV(int i){
            int p=start+i*stride;
            return small?new Point(BitConverter.ToUInt16(data,p)/65535.0,BitConverter.ToUInt16(data,p+2)/65535.0)
                        :new Point(BitConverter.ToSingle(data,p),BitConverter.ToSingle(data,p+4));
        }
    }

    sealed class Snapshot {
        readonly byte[] data;
        readonly int bin;
        readonly Map doc;
        readonly Dictionary<int,Model3DGroup> meshes=new Dictionary<int,Model3DGroup>();
        readonly Dictionary<int,Material> materials=new Dictionary<int,Material>();
        readonly HashSet<int> visited=new HashSet<int>();
        readonly Model3DGroup output=new Model3DGroup();
        public Snapshot(byte[] bytes){
            data=bytes;
            if(bytes.Length<20 || BitConverter.ToUInt32(bytes,0)!=0x46546c67 ||
               BitConverter.ToInt32(bytes,4)!=2 || BitConverter.ToUInt32(bytes,16)!=0x4e4f534a)throw Invalid();
            int length=BitConverter.ToInt32(bytes,12);
            if(length<2 || length>data.Length-20)throw Invalid();
            doc=(Map)new JavaScriptSerializer{MaxJsonLength=length}.DeserializeObject(Encoding.UTF8.GetString(bytes,20,length));
            bin=checked(28+length);
            if(List(doc,"meshes").Length>0 && (bin>bytes.Length || BitConverter.ToUInt32(bytes,bin-4)!=0x004e4942))throw Invalid();
        }
        Map Entry(string key,int id) => (Map)List(doc,key)[id];
        Channel Read(int id,int width){
            var a=Entry("accessors",id);
            return new Channel(data,bin,Entry("bufferViews",Int(a,"bufferView")),a,width);
        }
        public Model3DGroup Build(){
            var scene=Entry("scenes",Int(doc,"scene"));
            foreach(var node in List(scene,"nodes")) Visit(Convert.ToInt32(node),Matrix3D.Identity,0);
            output.Freeze();
            return output;
        }
        void Visit(int id,Matrix3D parent,int depth){
            if(depth>256 || !visited.Add(id))throw Invalid();
            var node=Entry("nodes",id);
            if(Obj(Obj(node,"extras"),"agent_render").ContainsKey("hidden") &&
               Convert.ToBoolean(Obj(Obj(node,"extras"),"agent_render")["hidden"]))return;
            var s=List(node,"scale");
            var r=List(node,"rotation");
            var t=List(node,"translation");
            var world=Matrix3D.Identity;
            world.Scale(new Vector3D(At(s,0,1),At(s,1,1),At(s,2,1)));
            world.Rotate(new Quaternion(At(r,0),At(r,1),At(r,2),At(r,3,1)));
            world.Translate(new Vector3D(At(t,0),At(t,1),At(t,2)));
            world.Append(parent);
            int mesh=Int(node,"mesh",-1);
            if(mesh>=0){
                if(!meshes.TryGetValue(mesh,out var model)){
                    model=new Model3DGroup();
                    foreach(Map primitive in List(Entry("meshes",mesh),"primitives")){
                        var part=Geometry(primitive);
                        if(part!=null)model.Children.Add(part);
                    }
                    model.Freeze();
                    meshes.Add(mesh,model);
                }
                var instance=new Model3DGroup{Transform=new MatrixTransform3D(world)};
                instance.Children.Add(model);
                output.Children.Add(instance);
            }
            foreach(var child in List(node,"children"))Visit(Convert.ToInt32(child),world,depth+1);
        }

        GeometryModel3D Geometry(Map primitive){
            var attrs=Obj(primitive,"attributes");
            int vertexId=Int(attrs,"POSITION");
            var positions=Read(vertexId,3);
            var indices=Read(Int(primitive,"indices"),1);
            if(indices.Count%3!=0)throw Invalid();
            var normal=attrs.ContainsKey("NORMAL")?Read(Int(attrs,"NORMAL"),3):default(Channel);
            int material=Int(primitive,"material",-1);
            var props=material<0?empty:Entry("materials",material);
            var pbr=Obj(props,"pbrMetallicRoughness");
            var tex=Obj(pbr,"baseColorTexture");
            string uvKey="TEXCOORD_"+Int(tex,"texCoord");
            var uv=tex.Count>0 && attrs.ContainsKey(uvKey)?Read(Int(attrs,uvKey),2):default(Channel);
            var transform=Obj(Obj(tex,"extensions"),"KHR_texture_transform");
            var scale=List(transform,"scale");
            var offset=List(transform,"offset");
            var rotate=Num(transform,"rotation");
            var cos=Math.Cos(rotate);
            var sin=Math.Sin(rotate);
            var points=new Point3DCollection();
            var normals=new Vector3DCollection();
            var coords=new PointCollection();
            var faces=new Int32Collection();

            // Collapse dense local cells for interactive display. Preserve the original
            // vertex attributes of each representative. Cycles always uses the full mesh.
            var bounds=Entry("accessors",vertexId);
            var lo=List(bounds,"min");
            var hi=List(bounds,"max");
            bool cluster=indices.Count>90000 && lo.Length==3 && hi.Length==3;
            int[] remap=cluster?new int[positions.Count]:null;
            var cells=new Dictionary<int,int>();
            double x0=At(lo,0),y0=At(lo,1),z0=At(lo,2);
            double dx=49/Math.Max(1e-12,At(hi,0)-x0),dy=49/Math.Max(1e-12,At(hi,1)-y0),dz=49/Math.Max(1e-12,At(hi,2)-z0);
            for(int i=0;i<positions.Count;i++){
                var point=positions.XYZ(i);
                if(cluster){
                    int cell=(int)((point.X-x0)*dx)+64*((int)((point.Y-y0)*dy)+64*(int)((point.Z-z0)*dz));
                    if(cells.TryGetValue(cell,out int existing)){remap[i]=existing;continue;}
                    cells.Add(cell,points.Count);
                    remap[i]=points.Count;
                }
                points.Add(point);
                if(normal.Count==positions.Count)normals.Add((Vector3D)normal.XYZ(i));
                if(uv.Count==positions.Count){
                    var p=uv.UV(i);
                    var u=p.X*At(scale,0,1);
                    var v=p.Y*At(scale,1,1);
                    coords.Add(new Point(u*cos-v*sin+At(offset,0),u*sin+v*cos+At(offset,1)));
                }
            }
            for(int i=0;i<indices.Count;i+=3){
                int a=indices.Index(i),b=indices.Index(i+1),c=indices.Index(i+2);
                if((uint)a>=positions.Count || (uint)b>=positions.Count || (uint)c>=positions.Count)throw Invalid();
                if(cluster){a=remap[a];b=remap[b];c=remap[c];}
                if(a==b||b==c||a==c)continue;
                faces.Add(a);faces.Add(b);faces.Add(c);
            }
            if(faces.Count==0)return null;
            var geo=new MeshGeometry3D{Positions=points,TriangleIndices=faces};
            if(normals.Count>0)geo.Normals=normals;
            if(coords.Count>0)geo.TextureCoordinates=coords;
            int key=material*2+(coords.Count>0?1:0);
            if(!materials.TryGetValue(key,out var finish)){
                finish=Surface(props,pbr,coords.Count>0?tex:empty);
                finish.Freeze();
                materials.Add(key,finish);
            }
            return new GeometryModel3D(geo,finish){BackMaterial=finish};
        }

        Material Surface(Map props,Map pbr,Map tex){
            var color=List(pbr,"baseColorFactor");
            var tone=Color.FromScRgb(1,(float)At(color,0,0.75),(float)At(color,1,0.75),(float)At(color,2,0.75));
            var alpha=props.ContainsKey("alphaMode")?At(color,3,1):1;
            Brush paint=Texture(tex,tone)??new SolidColorBrush(tone);
            paint.Opacity=alpha;
            var group=new MaterialGroup();
            group.Children.Add(new DiffuseMaterial(paint));
            var metal=Num(pbr,"metallicFactor");
            var rough=Num(pbr,"roughnessFactor",0.5);
            var shine=(float)((0.04+metal*0.45)*(1-rough*0.9)*alpha);
            if(shine>0.01)group.Children.Add(new SpecularMaterial(new SolidColorBrush(Color.FromScRgb(1,shine,shine,shine)),8+120*(1-rough)));
            var emit=List(props,"emissiveFactor");
            if(At(emit,0)+At(emit,1)+At(emit,2)>0){
                var c=Color.FromScRgb(1,(float)At(emit,0),(float)At(emit,1),(float)At(emit,2));
                group.Children.Add(new EmissiveMaterial(new SolidColorBrush(c)));
            }
            return group;
        }

        Brush Texture(Map tex, Color tint){
            if(tex.Count==0)return null;
            var texture=Entry("textures",Int(tex,"index"));
            if(!texture.ContainsKey("source"))return null;
            var image=Entry("images",Int(texture,"source"));
            if(!image.ContainsKey("bufferView"))return null;
            var view=Entry("bufferViews",Int(image,"bufferView"));
            int start=checked(bin+Int(view,"byteOffset")),length=Int(view,"byteLength");
            if(start<bin || length<=0 || length>data.Length-start)throw Invalid();
            try{
                using(var stream=new MemoryStream(data,start,length,false)){
                    var decoder=BitmapDecoder.Create(stream,BitmapCreateOptions.DelayCreation,BitmapCacheOption.None);
                    var frame=decoder.Frames[0];
                    if((long)frame.PixelWidth*frame.PixelHeight>67108864)return null;
                    var preview=new BitmapImage();
                    preview.BeginInit();
                    stream.Position=0;
                    preview.StreamSource=stream;
                    preview.CacheOption=BitmapCacheOption.OnLoad;
                    if(frame.PixelWidth>=frame.PixelHeight)preview.DecodePixelWidth=Math.Min(512,frame.PixelWidth);
                    else preview.DecodePixelHeight=Math.Min(512,frame.PixelHeight);
                    preview.EndInit();
                    var bgra=new FormatConvertedBitmap(preview,PixelFormats.Bgra32,null,0);
                    int w=bgra.PixelWidth,h=bgra.PixelHeight;
                    var pixels=new byte[checked(w*h*4)];
                    bgra.CopyPixels(pixels,w*4,0);
                    for(int i=0;i<pixels.Length;i+=4){
                        pixels[i]=(byte)(pixels[i]*tint.B/255);
                        pixels[i+1]=(byte)(pixels[i+1]*tint.G/255);
                        pixels[i+2]=(byte)(pixels[i+2]*tint.R/255);
                    }
                    var bitmap=BitmapSource.Create(w,h,96,96,PixelFormats.Bgra32,null,pixels,w*4);
                    return new ImageBrush(bitmap){TileMode=TileMode.Tile,ViewportUnits=BrushMappingMode.Absolute,Viewport=new Rect(0,0,1,1)};
                }
            }catch(Exception e) when(e is FileFormatException || e is NotSupportedException || e is ArgumentException || e is System.Runtime.InteropServices.COMException){
                // Retain the base color for images WIC cannot decode.
                return null;
            }
        }
    }
}
