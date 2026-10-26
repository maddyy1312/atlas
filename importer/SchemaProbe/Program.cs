// Authored schema reader. Game assemblies are opened as metadata, never executed.
using Mono.Cecil;
using System.Text.Json;
using ICSharpCode.Decompiler;
using ICSharpCode.Decompiler.CSharp;
using ICSharpCode.Decompiler.TypeSystem;
// Optional model dependency inspection uses the user's downloaded AssetStudio runtime.
// Reflection keeps that tool and its dependencies out of the distributed schema reader.
if(args.Length==4 && args[0]=="--decompile-type") {
 var inspect=new CSharpDecompiler(args[1],new DecompilerSettings {ThrowOnAssemblyResolveErrors=false});
 File.WriteAllText(args[3],inspect.DecompileTypeAsString(new FullTypeName(args[2])));return;
}
if(args.Length>=4 && (args[0]=="--asset-references" || args[0]=="--model-render-state")) {
 var tool=Path.GetFullPath(args[1]);var folder=Path.GetDirectoryName(tool)!;
 System.Runtime.Loader.AssemblyLoadContext.Default.Resolving += (_,name) => {var candidate=Path.Combine(folder,name.Name+".dll");return File.Exists(candidate)?System.Runtime.Loader.AssemblyLoadContext.Default.LoadFromAssemblyPath(candidate):null;};
 var studio=System.Runtime.Loader.AssemblyLoadContext.Default.LoadFromAssemblyPath(tool);
 var type=studio.GetType("AssetStudio.AssetsManager",true)!;var manager=Activator.CreateInstance(type)!;
 type.GetField("MeshLazyLoad")?.SetValue(manager,true);
 // External tables live in serialized-file metadata; skip decoding gameplay/mesh objects.
 var filterType=studio.GetType("AssetStudio.ClassIDType",true)!;var wanted=args[0]=="--model-render-state"?new[]{"GameObject","MeshRenderer","SkinnedMeshRenderer"}:new[]{"AssetBundle"};var filter=Array.CreateInstance(filterType,wanted.Length);for(int i=0;i<wanted.Length;i++)filter.SetValue(Enum.Parse(filterType,wanted[i]),i);
 type.GetMethod("SetAssetFilter",new[]{filter.GetType()})!.Invoke(manager,new object[]{filter});
 type.GetMethod("LoadFilesAndFolders",new[]{typeof(string[])})!.Invoke(manager,new object[]{args.Skip(3).ToArray()});
 var files=(System.Collections.IEnumerable)type.GetField("AssetsFileList")!.GetValue(manager)!;
 if(args[0]=="--model-render-state") {
  object? Field(object obj,string name) {for(var t=obj.GetType();t!=null;t=t.BaseType){var f=t.GetField(name,System.Reflection.BindingFlags.Instance|System.Reflection.BindingFlags.Public|System.Reflection.BindingFlags.NonPublic|System.Reflection.BindingFlags.DeclaredOnly);if(f!=null)return f.GetValue(obj);}return null;}
  var states=new Dictionary<string,Dictionary<string,object>>();
  foreach(var file in files) {
   var name=Convert.ToString(Field(file!,"fileName"))!;var records=new Dictionary<string,object>();
   var objects=Field(file!,"Objects") as System.Collections.IEnumerable;
   if(objects!=null) foreach(var entry in objects) {
    var obj=entry!.GetType().GetProperty("Value")?.GetValue(entry)??entry;
    if(obj.GetType().Name is not ("GameObject" or "MeshRenderer" or "SkinnedMeshRenderer"))continue;
    var id=Convert.ToString(Field(obj,"m_PathID"))!;var enabled=Field(obj,"m_Enabled");var active=Field(obj,"m_IsActive");
    // AssetStudio intentionally skips these Unity fields in its JSON objects.
    // Its own readers establish the version-dependent base layout; read only
    // the following flags, never infer visibility from material colour.
    var reader=Field(obj,"reader")!;var readerType=reader.GetType();readerType.GetMethod("Reset")!.Invoke(reader,null);
    if(obj.GetType().Name=="GameObject") {
      Activator.CreateInstance(studio.GetType("AssetStudio.GameObject",true)!,new[]{reader});
      readerType.GetMethod("ReadUInt16")!.Invoke(reader,null);active=readerType.GetMethod("ReadBoolean")!.Invoke(reader,null);
    } else {
      Activator.CreateInstance(studio.GetType("AssetStudio.MeshFilter",true)!,new[]{reader});
      var position=readerType.GetProperty("Position")!;position.SetValue(reader,Convert.ToInt64(position.GetValue(reader))-12);
      enabled=readerType.GetMethod("ReadBoolean")!.Invoke(reader,null);
    }

    records[id]=new {kind=obj.GetType().Name,enabled=enabled==null?(bool?)null:Convert.ToBoolean(enabled),active=active==null?(bool?)null:Convert.ToBoolean(active)};
   }
   states[name]=records;
  }
  File.WriteAllText(args[2],JsonSerializer.Serialize(states));type.GetMethod("Clear")!.Invoke(manager,null);return;
 }
 var result=new Dictionary<string,string[]>();
 foreach(var file in files){var ft=file!.GetType();var name=(string)ft.GetField("fileName")!.GetValue(file)!;var externals=(System.Collections.IEnumerable)ft.GetField("m_Externals")!.GetValue(file)!;var paths=new List<string>();foreach(var external in externals)paths.Add((string)external!.GetType().GetField("fileName")!.GetValue(external)!);result[name]=paths.ToArray();}
 File.WriteAllText(args[2],JsonSerializer.Serialize(result));type.GetMethod("Clear")!.Invoke(manager,null);return;
}
if (args.Length < 2 || args.Length > 3) throw new ArgumentException("SchemaProbe <Managed/Assembly-CSharp.dll> <output evidence directory> [comma-separated additional types]");
var input = Path.GetFullPath(args[0]); var output = Path.GetFullPath(args[1]); Directory.CreateDirectory(output);
var resolver = new DefaultAssemblyResolver(); resolver.AddSearchDirectory(Path.GetDirectoryName(input));
using var assembly = AssemblyDefinition.ReadAssembly(input, new ReaderParameters { AssemblyResolver = resolver });
IEnumerable<TypeDefinition> Types(IEnumerable<TypeDefinition> roots) { foreach (var t in roots) { yield return t; foreach (var child in Types(t.NestedTypes)) yield return child; } }
var types = Types(assembly.MainModule.Types).ToList();
foreach (var name in new[] { "TechType", "BiomeType" }) {
 var t = types.Single(t => t.Name == name && t.IsEnum);
 File.WriteAllText(Path.Combine(output, name + ".cs"), "public enum " + name + "\n{\n" + string.Join("\n",t.Fields.Where(f=>f.HasConstant).Select(f=>"    " + f.Name + " = " + Convert.ToInt64(f.Constant) + ",")) + "\n}\n");
}
bool Has(TypeDefinition t, string marker, HashSet<string>? seen=null) { seen ??= new(); if (!seen.Add(t.FullName)) return false; if (t.Name == marker || t.Interfaces.Any(i=>i.InterfaceType.Name == marker)) return true; try { return t.BaseType != null && Has(t.BaseType.Resolve(),marker,seen); } catch { return false; } }
var hierarchy = new Dictionary<string,string[]>();
foreach (var marker in new[] { "IHandTarget", "Pickupable", "Creature", "Plantable" }) hierarchy[marker] = types.Where(t=>Has(t,marker)).Select(t=>t.Name).Distinct().OrderBy(n=>n).ToArray();
File.WriteAllText(Path.Combine(output,"object-component-hierarchy.json"), JsonSerializer.Serialize(hierarchy));
var settings = new DecompilerSettings { ThrowOnAssemblyResolveErrors = false };
var decompiler = new CSharpDecompiler(input, settings);
File.WriteAllText(Path.Combine(output,"hazards-CrashedShipExploder.cs"), decompiler.DecompileTypeAsString(new FullTypeName("CrashedShipExploder")));
var extra = new[] { "CraftData" }.Concat(args.Length == 3 ? args[2].Split(',', StringSplitOptions.RemoveEmptyEntries) : Array.Empty<string>()).Distinct();
foreach (var name in extra) {
 var type = types.SingleOrDefault(t => t.FullName.Replace('/', '+') == name || t.FullName == name || t.Name == name);
 if (type == null) throw new ArgumentException("Game type not found: " + name);
 var safeName = string.Concat(name.Select(c => char.IsLetterOrDigit(c) || c == '_' || c == '.' ? c : '_'));
 File.WriteAllText(Path.Combine(output, safeName + ".cs"), decompiler.DecompileTypeAsString(new FullTypeName(type.FullName.Replace('/', '+'))));
}
// Resolve literal encyclopedia grants directly from IL. A bounded straight-line
// argument window avoids matching unrelated strings elsewhere in a method.
var grants = new List<object>();
foreach (var t in types) foreach (var method in t.Methods.Where(m=>m.HasBody)) {
 var il=method.Body.Instructions;
 for(int i=0;i<il.Count;i++) {
  if(il[i].OpCode.Code!=Mono.Cecil.Cil.Code.Ldstr || il[i].Operand is not string entry) continue;
  for(int j=i+1;j<Math.Min(i+7,il.Count);j++) {
   if(il[j].Operand is MethodReference call) {
    if(call.DeclaringType.Name=="PDAEncyclopedia" && call.Name=="Add") grants.Add(new {entry,method=t.FullName+"."+method.Name,source="Assembly-CSharp.dll / "+method.FullName+" / IL_"+il[j].Offset.ToString("x4")});
    break;
   }
   if(il[j].OpCode.FlowControl is Mono.Cecil.Cil.FlowControl.Branch or Mono.Cecil.Cil.FlowControl.Cond_Branch or Mono.Cecil.Cil.FlowControl.Return) break;
  }
 }
}
File.WriteAllText(Path.Combine(output,"encyclopedia-code.json"),JsonSerializer.Serialize(new {grants}));
Console.WriteLine("Generated enum, interaction hierarchy, crafting and requested code evidence from selected game.");

uint? headerVersion = null;
foreach (var bindingPath in Directory.EnumerateFiles(Path.GetDirectoryName(input)!, "*.dll")) {
 using var binding = AssemblyDefinition.ReadAssembly(bindingPath);
 var version = binding.MainModule.Types.FirstOrDefault(t => t.FullName == "FMOD.VERSION")?.Fields.FirstOrDefault(f => f.Name == "number" && f.HasConstant);
 if (version != null) { headerVersion = Convert.ToUInt32(version.Constant); break; }
}
if (headerVersion == null) throw new ArgumentException("Selected game has no FMOD binding version.");
File.WriteAllText(Path.Combine(output, "fmod-binding.json"), JsonSerializer.Serialize(new { header_version = headerVersion.Value }));
