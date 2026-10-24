// Authored offline adapter: the selected game's managed mesher supplies terrain geometry.
// Game assemblies are resolved from the selected installation and are never redistributed.
using System.Reflection;
using System.Runtime.InteropServices;
using System.Buffers.Binary;
using System.Runtime.CompilerServices;
using System.Runtime.Loader;
using System.Text;
using System.Text.Json;
using UnityEngine;

internal static class Program
{
    static int Main(string[] args)
    {
        try
        {
            if (args.Length < 3) throw new ArgumentException("TerrainProbe <game data folder> <output folder> <metadata.json> [batch-x,batch-y,batch-z]");
            var managed = Path.GetFullPath(Path.Combine(args[0], "Managed"));
            AssemblyLoadContext.Default.Resolving += (context, name) =>
            {
                var file = Path.Combine(managed, name.Name + ".dll");
                return File.Exists(file) ? context.LoadFromAssemblyPath(file) : null;
            };
            return Run(args);
        }
        catch (Exception e) { Console.Error.WriteLine(e); return 1; }
    }
    [MethodImpl(MethodImplOptions.NoInlining)]
    static int Run(string[] args) => Terrain.Run(args);
}

// Byte-exact density records stay in bounded batch caches. Coordinates are native one-metre voxels.
internal sealed class Terrain : IVoxeland, IVoxelandChunk
{
    readonly string cache;
    readonly int[] dims;
    readonly Dictionary<(int, int, int), byte[][]> batches = new();
    readonly Queue<(int, int, int)> order = new();
    readonly Vector3 origin;
    bool selfTest;
    public VoxelandChunkWorkspace ws { get; } = new();
    public List<VoxelandChunk.TypeUse> usedTypes { get; } = new();
    public IVoxeland land => this;
    public int downsamples => 0;
    public int offsetX { get; private set; }
    public int offsetY { get; private set; }
    public int offsetZ { get; private set; }
    public int meshRes => 32;
    public bool skipHiRes => false;
    public float surfaceDensityValue => 0;
    public bool disableGrass => true;
    public bool debugThoroughTopologyChecks => false;
    public bool debugBlocky => false;
    public bool debugLogMeshing => false;
    public bool debugOneType => false;
    public VoxelandNormalsSmooth normalsSmooth => VoxelandNormalsSmooth.mesh;
    public Voxeland.FaceCreator faceCreator => null!;
    public VoxelandBlockType[] types { get; }
    public Int3 meshMins => new(-1);
    public Int3 meshMaxs => new(-1);
    public VoxelandData data => null!;
    public bool IsLimitedMeshing() => false;
    public void OnTypeUsed(byte type) => VoxelandChunk.OnTypeUsed(usedTypes, type);
    public bool IsBlockVisible(int x, int y, int z) => VoxelandChunk.IsBlockVisible(meshRes, x, y, z);
    public Vector3 ComputeSurfaceIntersection(Vector3 a, Vector3 b, byte da, byte db) => VoxelandChunk.ComputeSurfaceIntersection(a, b, da, db, 0, 0);
    public IEnumerable<VoxelandChunk.GrassPos> EnumerateGrass(VoxelandTypeBase settings, byte filter, int seed, double reduction) => Array.Empty<VoxelandChunk.GrassPos>();
    Terrain(string game, string metadata)
    {
        var roots = Directory.GetDirectories(Path.Combine(game, "StreamingAssets", "SNUnmanagedData"))
            .Where(p => Directory.Exists(Path.Combine(p, "CompiledOctreesCache"))).ToArray();
        if (roots.Length != 1) throw new InvalidDataException("Expected one terrain world in the selected installation.");
        cache = Path.Combine(roots[0], "CompiledOctreesCache");
        // index.txt is escaped text in this shipped world, rather than ordinary physical lines.
        var lines = File.ReadAllText(Path.Combine(roots[0], "index.txt")).Replace("\\r\\n", "\n").Split('\n');
        dims = lines[2].Split(' ', StringSplitOptions.RemoveEmptyEntries).Select(int.Parse).ToArray();
        if (dims.Length != 3 || !dims.SequenceEqual(new[] { 128, 100, 128 }) || lines[3].Trim() != "32" || lines[4].Trim() != "5 5 5") throw new InvalidDataException("Unsupported terrain tree/batch dimensions.");
        using var meta = JsonDocument.Parse(File.ReadAllText(metadata));
        var o = meta.RootElement.GetProperty("origin"); origin = new(o[0].GetSingle(), o[1].GetSingle(), o[2].GetSingle());
        types = Enumerable.Range(0, 256).Select(_ => new VoxelandBlockType()).ToArray();
        ws.rws = new Voxeland.RasterWorkspace();
    }
    byte[][] Batch(int x, int y, int z)
    {
        var key = (x, y, z); if (batches.TryGetValue(key, out var existing)) return existing;
        var result = new byte[125][];
        var file = Path.Combine(cache, $"compiled-batch-{x}-{y}-{z}.optoctrees");
        if (File.Exists(file))
        {
            using var reader = new BinaryReader(File.OpenRead(file));
            if (reader.ReadInt32() != 4) throw new InvalidDataException($"Unsupported terrain version: {file}");
            for (int a = 0; a < 5; a++) for (int b = 0; b < 5; b++) for (int c = 0; c < 5; c++)
                    {
                        if (x * 5 + a >= dims[0] || y * 5 + b >= dims[1] || z * 5 + c >= dims[2]) continue;
                        int count = reader.ReadUInt16(); var bytes = reader.ReadBytes(count * 4);
                        if (count == 0 || bytes.Length != count * 4) throw new InvalidDataException($"Truncated terrain tree: {file}");
                        result[a * 25 + b * 5 + c] = bytes;
                    }
            if (reader.BaseStream.Position != reader.BaseStream.Length) throw new InvalidDataException($"Trailing terrain bytes: {file}");
        }
        // A 3m halo can touch eight neighbouring batches. Keep enough for that neighbourhood.
        if (order.Count >= 32) batches.Remove(order.Dequeue());
        order.Enqueue(key); batches[key] = result; return result;
    }
    byte[]? Tree(int tx, int ty, int tz)
    {
        if (tx < 0 || ty < 0 || tz < 0 || tx >= dims[0] || ty >= dims[1] || tz >= dims[2]) return null;
        return Batch(tx / 5, ty / 5, tz / 5)[tx % 5 * 25 + ty % 5 * 5 + tz % 5];
    }
    static bool Solid(byte type, byte density) => density == 0 ? type > 0 : density >= 126;
    (byte type, byte density) Voxel(int x, int y, int z)
    {
        if (selfTest) return y <= 10 ? ((byte)1, y == 10 ? (byte)189 : (byte)0) : ((byte)0, y == 11 ? (byte)63 : (byte)0);
        if (x < 0 || y < 0 || z < 0 || x >= dims[0] * 32 || y >= dims[1] * 32 || z >= dims[2] * 32) return (0, 0);
        int tx = x / 32, ty = y / 32, tz = z / 32;
        var nodes = Tree(tx, ty, tz);
        if (nodes == null) return (0, 0);
        int node = 0;
        for (int bit = 16; ; bit >>= 1)
        {
            int p = node * 4;
            if (p + 4 > nodes.Length) throw new InvalidDataException("Terrain child outside tree.");
            int child = nodes[p + 2] | nodes[p + 3] << 8;
            if (child == 0) return (nodes[p], nodes[p + 1]);
            if (bit == 0) throw new InvalidDataException("Terrain tree exceeds one-metre depth.");
            node = child + ((x & bit) != 0 ? 4 : 0) + ((y & bit) != 0 ? 2 : 0) + ((z & bit) != 0 ? 1 : 0);
        }
    }
    public void RasterizeVoxels(Voxeland.RasterWorkspace raster, int x, int y, int z, int lod)
    {
        if (lod != 0) throw new InvalidOperationException("Full terrain must be meshed at LOD0.");
        // Clear reused workspaces so absent and out-of-world roots remain air in the halo.
        for (int a = 0; a < raster.size.x; a++) for (int b = 0; b < raster.size.y; b++) for (int c = 0; c < raster.size.z; c++)
                {
                    if (selfTest) { var v = Voxel(x + a, y + b, z + c); raster.typesGrid[a, b, c] = v.type; raster.densityGrid[a, b, c] = v.density; }
                    else { raster.typesGrid[a, b, c] = 0; raster.densityGrid[a, b, c] = 0; }
                }
        if (selfTest) return;
        int ex = x + raster.size.x, ey = y + raster.size.y, ez = z + raster.size.z;
        for (int tx = Math.Max(0, (int)Math.Floor(x / 32.0)); tx <= Math.Min(dims[0] - 1, (ex - 1) / 32); tx++)
            for (int ty = Math.Max(0, (int)Math.Floor(y / 32.0)); ty <= Math.Min(dims[1] - 1, (ey - 1) / 32); ty++)
                for (int tz = Math.Max(0, (int)Math.Floor(z / 32.0)); tz <= Math.Min(dims[2] - 1, (ez - 1) / 32); tz++)
                {
                    var nodes = Tree(tx, ty, tz); if (nodes == null) continue;
                    void Fill(int node, int ox, int oy, int oz, int size)
                    {
                        int ax = Math.Max(x, ox), ay = Math.Max(y, oy), az = Math.Max(z, oz);
                        int bx = Math.Min(ex, ox + size), by = Math.Min(ey, oy + size), bz = Math.Min(ez, oz + size);
                        if (ax >= bx || ay >= by || az >= bz) return;
                        int p = node * 4;
                        if (p < 0 || p + 4 > nodes.Length) throw new InvalidDataException("Terrain child outside tree.");
                        int child = nodes[p + 2] | nodes[p + 3] << 8;
                        if (child == 0)
                        {
                            byte type = nodes[p], density = nodes[p + 1];
                            for (int a = ax; a < bx; a++) for (int b = ay; b < by; b++) for (int c = az; c < bz; c++)
                                    {
                                        raster.typesGrid[a - x, b - y, c - z] = type; raster.densityGrid[a - x, b - y, c - z] = density;
                                    }
                        }
                        else
                        {
                            if (size <= 1) throw new InvalidDataException("Terrain tree exceeds one-metre depth.");
                            if ((child + 8) * 4 > nodes.Length) throw new InvalidDataException("Terrain child outside tree.");
                            int half = size / 2;
                            for (int i = 0; i < 8; i++) Fill(child + i, ox + ((i & 4) != 0 ? half : 0), oy + ((i & 2) != 0 ? half : 0), oz + ((i & 1) != 0 ? half : 0), half);
                        }
                    }
                    Fill(0, tx * 32, ty * 32, tz * 32, 32);
                }
    }
    long ValidateRaster(int bx, int by, int bz)
    {
        long compared = 0; ws.SetSize(meshRes);
        for (int tx = 0; tx < 5; tx++) for (int ty = 0; ty < 5; ty++) for (int tz = 0; tz < 5; tz++)
                {
                    int x = (bx * 5 + tx) * 32 - 3, y = (by * 5 + ty) * 32 - 3, z = (bz * 5 + tz) * 32 - 3;
                    RasterizeVoxels(ws.rws, x, y, z, 0);
                    for (int a = 0; a < ws.rws.size.x; a++) for (int b = 0; b < ws.rws.size.y; b++) for (int c = 0; c < ws.rws.size.z; c++)
                            {
                                var expected = Voxel(x + a, y + b, z + c);
                                if (ws.rws.typesGrid[a, b, c] != expected.type || ws.rws.densityGrid[a, b, c] != expected.density)
                                    throw new InvalidDataException($"Raster mismatch at {x + a},{y + b},{z + c}");
                                compared++;
                            }
                }
        return compared;
    }
    // Binary stream stores world-space triangles and per-vertex normal Y; no OBJ axis conversion.
    long WriteTree(BinaryWriter writer, int x, int y, int z)
    {
        offsetX = x * 32; offsetY = y * 32; offsetZ = z * 32;
        ws.SetSize(meshRes);
        VoxelandChunk.BuildMesh(this, false, int.MaxValue);
        long count = 0;
        int[] tri = { 0, 1, 7, 1, 8, 7, 8, 1, 2, 2, 3, 8, 5, 8, 3, 3, 4, 5, 6, 7, 8, 8, 5, 6 };
        var offset = new Vector3(offsetX, offsetY, offsetZ) + origin;
        Span<float> values = stackalloc float[12];
        foreach (var face in ws.visibleFaces)
        {
            for (int i = 0; i < tri.Length; i += 3)
            {
                var a = face.verts[tri[i]]; var b = face.verts[tri[i + 1]]; var c = face.verts[tri[i + 2]];
                var pa = a.pos + offset; var pb = b.pos + offset; var pc = c.pos + offset;
                values[0] = pa.x; values[1] = pa.y; values[2] = pa.z; values[3] = pb.x; values[4] = pb.y; values[5] = pb.z;
                values[6] = pc.x; values[7] = pc.y; values[8] = pc.z; values[9] = a.normal.y; values[10] = b.normal.y; values[11] = c.normal.y;
                var bytes = MemoryMarshal.AsBytes(values);
                if (!BitConverter.IsLittleEndian) for (int j = 0; j < 12; j++) BinaryPrimitives.WriteSingleLittleEndian(bytes.Slice(j * 4, 4), values[j]);
                writer.Write(bytes); count++;
            }
        }
        return count;
    }
    public static int Run(string[] args)
    {
        var terrain = new Terrain(args[0], args[2]); Directory.CreateDirectory(args[1]);
        if (args.Length == 4 && args[3] == "--self-test")
        {
            terrain.selfTest = true;
            var file = Path.Combine(args[1], "flat-plane.atlasmesh");
            using var writer = new BinaryWriter(File.Create(file));
            writer.Write(Encoding.ASCII.GetBytes("ATLASM01")); writer.Write(0L);
            var count = terrain.WriteTree(writer, 0, 0, 0); writer.BaseStream.Position = 8; writer.Write(count);
            Console.WriteLine(JsonSerializer.Serialize(new { triangles = count, expected_world_y = terrain.origin.y + 11 }));
            return 0;
        }
        if (Array.IndexOf(args, "--validate-raster") >= 0)
        {
            var xyz = args.Last().Split(',').Select(int.Parse).ToArray();
            Console.WriteLine(JsonSerializer.Serialize(new { validated_voxels = terrain.ValidateRaster(xyz[0], xyz[1], xyz[2]) })); return 0;
        }
        bool stream = Array.IndexOf(args, "--stream") >= 0;
        var selector = args.Skip(3).FirstOrDefault(v => v != "--stream");
        var files = Directory.GetFiles(terrain.cache, "compiled-batch-*.optoctrees").OrderBy(p => p).ToArray();
        if (selector != null) { var xyz = selector.Split(',').Select(int.Parse).ToArray(); files = new[] { Path.Combine(terrain.cache, $"compiled-batch-{xyz[0]}-{xyz[1]}-{xyz[2]}.optoctrees") }; }
        long total = 0; int completed = 0;
        foreach (var file in files)
        {
            var xyz = Path.GetFileNameWithoutExtension(file)[15..].Split('-').Select(int.Parse).ToArray();
            var batch = terrain.Batch(xyz[0], xyz[1], xyz[2]);
            var output = Path.Combine(args[1], $"batch-{xyz[0]}-{xyz[1]}-{xyz[2]}.atlasmesh");
            using (var writer = new BinaryWriter(File.Create(output)))
            {
                writer.Write(Encoding.ASCII.GetBytes("ATLASM01")); writer.Write(0L); long count = 0;
                for (int x = 0; x < 5; x++) for (int y = 0; y < 5; y++) for (int z = 0; z < 5; z++)
                        {
                            var nodes = batch[x * 25 + y * 5 + z]; if (nodes == null) continue;
                            // Uniform trees can still have a surface on a neighbouring-tree boundary.
                            if (nodes.Length == 4)
                            {
                                bool solid = Solid(nodes[0], nodes[1]); bool same = true;
                                foreach (var d in new[] { (1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1) })
                                {
                                    var q = terrain.Tree(xyz[0] * 5 + x + d.Item1, xyz[1] * 5 + y + d.Item2, xyz[2] * 5 + z + d.Item3);
                                    if (q != null && q.Length != 4 || (q == null ? false : Solid(q[0], q[1])) != solid) { same = false; break; }
                                }
                                if (same) continue;
                            }
                            count += terrain.WriteTree(writer, xyz[0] * 5 + x, xyz[1] * 5 + y, xyz[2] * 5 + z);
                        }
                writer.BaseStream.Position = 8; writer.Write(count); total += count;
            }
            Console.WriteLine(JsonSerializer.Serialize(new { batch = ++completed, batches = files.Length, triangles = total, file = Path.GetFullPath(output) }));
            // The coordinator acknowledges only after both rasterizers consume and release this batch.
            if (stream && Console.ReadLine() != "next") throw new IOException("Terrain streaming coordinator disconnected.");
        }
        return 0;
    }
}
