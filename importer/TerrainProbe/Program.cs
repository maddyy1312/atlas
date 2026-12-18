// Authored offline adapter: the selected game's managed mesher supplies terrain geometry.
// Game assemblies are resolved from the selected installation and are never redistributed.
using System.Reflection;
using System.IO.Compression;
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
#if BELOW_ZERO
    public IEnumerable<VoxelandChunk.GrassPos> EnumerateGrass(VoxelandGrassTypeBase settings, byte filter, int seed, double reduction) => Array.Empty<VoxelandChunk.GrassPos>();
#else
    public IEnumerable<VoxelandChunk.GrassPos> EnumerateGrass(VoxelandTypeBase settings, byte filter, int seed, double reduction) => Array.Empty<VoxelandChunk.GrassPos>();
#endif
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
        var offset = new Vector3(offsetX, offsetY, offsetZ) + origin;
        Span<float> faceValues = stackalloc float[96];
        foreach (var face in ws.visibleFaces)
        {
            for (int i = 0; i < FaceTriangles.Length; i += 3)
            {
                var values = faceValues.Slice(i / 3 * 12, 12);
                var a = face.verts[FaceTriangles[i]]; var b = face.verts[FaceTriangles[i + 1]]; var c = face.verts[FaceTriangles[i + 2]];
                var pa = a.pos + offset; var pb = b.pos + offset; var pc = c.pos + offset;
                values[0] = pa.x; values[1] = pa.y; values[2] = pa.z; values[3] = pb.x; values[4] = pb.y; values[5] = pb.z;
                values[6] = pc.x; values[7] = pc.y; values[8] = pc.z; values[9] = a.normal.y; values[10] = b.normal.y; values[11] = c.normal.y;
                count++;
            }
            // All eight triangles share one buffered write; byte order and face order
            // remain identical to the original per-triangle stream.
            var bytes = MemoryMarshal.AsBytes(faceValues);
            if (!BitConverter.IsLittleEndian) for (int j = 0; j < 96; j++) BinaryPrimitives.WriteSingleLittleEndian(bytes.Slice(j * 4, 4), faceValues[j]);
            writer.Write(bytes);
        }
        return count;
    }
    // Sample the original viewer vertices: geometry is never rebuilt or reordered here.
    // BuildMesh treats density >=126 as solid, and density zero uses type occupancy.
    byte MaterialAt(Vector3 world, Vector3 normal, out int probeStage)
    {
        var point = world - origin;
        byte NearestCorners(Vector3 q)
        {
            int x = (int)Math.Floor(q.x), y = (int)Math.Floor(q.y), z = (int)Math.Floor(q.z);
            byte best = 0; float distance = float.PositiveInfinity;
            for (int a = 0; a < 2; a++) for (int b = 0; b < 2; b++) for (int c = 0; c < 2; c++)
            {
                var v = Voxel(x + a, y + b, z + c);
                if (v.type == 0 || !Solid(v.type, v.density)) continue;
                float dx = x + a - q.x, dy = y + b - q.y, dz = z + c - q.z;
                float d = dx * dx + dy * dy + dz * dz;
                if (d < distance) { distance = d; best = v.type; }
            }
            return best;
        }
        probeStage = 0;
        byte local = NearestCorners(point); if (local != 0) return local;
        float magnitude = (float)Math.Sqrt(normal.x * normal.x + normal.y * normal.y + normal.z * normal.z);
        if (magnitude > 0.00001f) normal /= magnitude; else normal = new Vector3(0, 1, 0);
        // Clustered viewer vertices can move several metres from the real boundary.
        // Probe inward first, then outward; both sides are required for cave surfaces.
        for (int radius = 1; radius <= 16; radius *= 2)
        {
            probeStage = radius;
            byte value = NearestCorners(point - normal * radius); if (value != 0) return value;
            value = NearestCorners(point + normal * radius); if (value != 0) return value;
        }
        // Averaged normals can be unreliable at corners. Bounded neighbouring probes
        // still use real occupied voxels, never a biome or colour approximation.
        for (int radius = 1; radius <= 16; radius *= 2)
        {
            probeStage = 32 + radius;
            foreach (var direction in MaterialAxes)
            {
                byte value = NearestCorners(point + direction * radius); if (value != 0) return value;
            }
        }
        probeStage = 0; return 0;
    }
    static readonly int[] FaceTriangles = { 0, 1, 7, 1, 8, 7, 8, 1, 2, 2, 3, 8, 5, 8, 3, 3, 4, 5, 6, 7, 8, 8, 5, 6 };
    static readonly (int, int, int)[] NeighbourTrees = { (1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1) };
    static readonly Vector3[] MaterialAxes = { new(1,0,0), new(-1,0,0), new(0,1,0), new(0,-1,0), new(0,0,1), new(0,0,-1) };
    int SampleMaterials(string output, string mesh)
    {
        Directory.CreateDirectory(output);
        using var source = new FileStream(mesh, FileMode.Open, FileAccess.Read, FileShare.Read, 1024 * 1024);
        using var decoded = new MemoryStream();
        if (mesh.EndsWith(".z", StringComparison.OrdinalIgnoreCase))
        {
            using var inflater = new ZLibStream(source, CompressionMode.Decompress, leaveOpen: true);
            byte[] block = new byte[1024 * 1024]; int count;
            // ATLAS3D1's per-tile native budget is 10M vertices + 36M indices.
            const long maximumBytes = 40L + 10000000L * 24 + 36000000L * 4;
            while ((count = inflater.Read(block, 0, block.Length)) > 0)
            {
                if (decoded.Length + count > maximumBytes) throw new InvalidDataException("Terrain tile exceeds bounded decoding budget.");
                decoded.Write(block, 0, count);
            }
            decoded.Position = 0;
        }
        using var reader = new BinaryReader(mesh.EndsWith(".z", StringComparison.OrdinalIgnoreCase) ? decoded : source);
        if (reader.BaseStream.Length < 40 || Encoding.ASCII.GetString(reader.ReadBytes(8)) != "ATLAS3D1")
            throw new InvalidDataException("Invalid ATLAS3D1 terrain mesh header.");
        uint vertices = reader.ReadUInt32(), indices = reader.ReadUInt32();
        long expected = checked(40L + (long)vertices * 24 + (long)indices * 4);
        if (vertices == 0 || indices == 0 || indices % 3 != 0 || reader.BaseStream.Length != expected)
            throw new InvalidDataException("Terrain mesh counts or byte length are invalid.");
        for (int i = 0; i < 6; i++) if (!float.IsFinite(reader.ReadSingle())) throw new InvalidDataException("Nonfinite terrain bounds.");
        string target = Path.Combine(output, "vertex-types.bin"), temporary = target + "." + Guid.NewGuid().ToString("N") + ".tmp";
        var histogram = new long[256]; var stages = new SortedDictionary<int, long>(); long unresolved = 0, unresolvedMissingTree = 0, unresolvedPresentTree = 0;
        var started = System.Diagnostics.Stopwatch.StartNew();
        try
        {
            using (var writer = new BinaryWriter(new FileStream(temporary, FileMode.CreateNew, FileAccess.Write, FileShare.None, 1024 * 1024)))
            {
                for (uint i = 0; i < vertices; i++)
                {
                    float x = reader.ReadSingle(), y = reader.ReadSingle(), z = reader.ReadSingle();
                    float nx = reader.ReadSingle(), ny = reader.ReadSingle(), nz = reader.ReadSingle();
                    if (!float.IsFinite(x) || !float.IsFinite(y) || !float.IsFinite(z) || !float.IsFinite(nx) || !float.IsFinite(ny) || !float.IsFinite(nz))
                        throw new InvalidDataException($"Nonfinite terrain vertex {i}.");
                    // Reject enormous finite coordinates before float-to-int conversion.
                    if (Math.Abs(x - origin.x) > 1000000 || Math.Abs(y - origin.y) > 1000000 || Math.Abs(z - origin.z) > 1000000)
                        throw new InvalidDataException($"Terrain vertex {i} is outside supported coordinates.");
                    byte type = MaterialAt(new Vector3(x,y,z), new Vector3(nx,ny,nz), out int stage);
                    writer.Write(type); histogram[type]++;
                    if (type == 0)
                    {
                        unresolved++;
                        // Mini2 includes a deep/outside hull for which some installations
                        // ship no editable octrees. Keep that absence visible as type 0.
                        int tx = (int)Math.Floor((x - origin.x) / 32), ty = (int)Math.Floor((y - origin.y) / 32), tz = (int)Math.Floor((z - origin.z) / 32);
                        if (Tree(tx, ty, tz) == null) unresolvedMissingTree++; else unresolvedPresentTree++;
                    }
                    stages.TryGetValue(stage, out long count); stages[stage] = count + 1;
                    if ((i + 1) % 100000 == 0) Console.WriteLine(JsonSerializer.Serialize(new { mode = "materials", sampled_vertices = i + 1, vertices, unmapped_vertices = unresolved, elapsed_seconds = started.Elapsed.TotalSeconds }));
                }
                for (uint i = 0; i < indices; i++) if (reader.ReadUInt32() >= vertices) throw new InvalidDataException($"Terrain index {i} is outside vertex array.");
            }
            ulong signature = 14695981039346656037UL;
            reader.BaseStream.Position = 0;
            byte[] hashBuffer = new byte[1024 * 1024]; int hashRead;
            while ((hashRead = reader.BaseStream.Read(hashBuffer, 0, hashBuffer.Length)) > 0)
                for (int i = 0; i < hashRead; i++) signature = unchecked((signature ^ hashBuffer[i]) * 1099511628211UL);
            reader.BaseStream.Position = 0;
            string sha256 = Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(reader.BaseStream)).ToLowerInvariant();
            File.Move(temporary, target, true);
            var report = new { mode = "materials", mesh = Path.GetFullPath(mesh), vertices, indices, vertex_count = vertices, index_count = indices, geometry_signature = signature.ToString("x16"), source_mesh_sha256 = sha256, output = Path.GetFullPath(target), unmapped_vertices = unresolved, unmapped_missing_tree_vertices = unresolvedMissingTree, unmapped_present_tree_vertices = unresolvedPresentTree,
                elapsed_seconds = started.Elapsed.TotalSeconds, origin = new[] { origin.x, origin.y, origin.z }, solid_density_threshold = 126,
                material_counts = histogram.Select((count, type) => new { type, count }).Where(v => v.count > 0), probe_stages = stages };
            string json = JsonSerializer.Serialize(report, new JsonSerializerOptions { WriteIndented = true });
            File.WriteAllText(Path.Combine(output, "material-sampling.json"), json);
            Console.WriteLine(JsonSerializer.Serialize(report)); return 0;
        }
        finally { if (File.Exists(temporary)) File.Delete(temporary); }
    }
    public static int Run(string[] args)
    {
        var terrain = new Terrain(args[0], args[2]); Directory.CreateDirectory(args[1]);
        if (args.Length >= 4 && args[3] == "--materials-folder")
        {
            if (args.Length != 5) throw new ArgumentException("--materials-folder requires one mesh3d directory.");
            string folder = Path.GetFullPath(args[4]);
            // Validate every tile path before sampling any of them.
            var entriesList = new List<(string key, string mesh, string output)>();
            var seenKeys = new HashSet<string>();
            using (var index = JsonDocument.Parse(File.ReadAllText(Path.Combine(folder, "index.json"))))
            {
                if (index.RootElement.TryGetProperty("tiles", out var entries)) foreach (var entry in entries.EnumerateArray())
                {
                    string key = entry.GetProperty("key").GetString() ?? throw new InvalidDataException("Missing tile key.");
                    if (key != Path.GetFileName(key) || key == "." || key == "..") throw new InvalidDataException("Invalid tile key.");
                    if (!seenKeys.Add(key)) throw new InvalidDataException("Duplicate tile key.");
                    string relative = entry.GetProperty("file").GetString() ?? throw new InvalidDataException("Missing tile path.");
                    string mesh = Path.GetFullPath(Path.Combine(folder, relative));
                    if (!mesh.StartsWith(folder + Path.DirectorySeparatorChar, StringComparison.Ordinal)) throw new InvalidDataException("Tile escapes mesh directory.");
                    entriesList.Add((key, mesh, Path.Combine(args[1], "tiles", key)));
                }
            }
            // The overview and each tile sample independently: material lookup
            // only reads the octrees, and each thread owns its Terrain (batch
            // cache and workspace are not shared), so per-tile outputs are
            // identical to serial sampling. Results are stored by index to
            // keep the sampling index in its original order. Sampling every
            // tile on one thread dominated this stage.
            var tiles = new object[entriesList.Count];
            var samplingStarted = System.Diagnostics.Stopwatch.StartNew();
            using var local = new ThreadLocal<Terrain>(() => new Terrain(args[0], args[2]));
            try
            {
                Parallel.For(0, entriesList.Count + 1,
                    new ParallelOptions { MaxDegreeOfParallelism = Math.Min(8, Environment.ProcessorCount) },
                    i =>
                    {
                        if (i == 0)
                        {
                            local.Value!.SampleMaterials(args[1], Path.Combine(folder, "terrain.bin"));
                            return;
                        }
                        var (key, mesh, output) = entriesList[i - 1];
                        local.Value!.SampleMaterials(output, mesh);
                        using var report = JsonDocument.Parse(File.ReadAllText(Path.Combine(output, "material-sampling.json")));
                        tiles[i - 1] = new { key, file = "tiles/" + key + "/vertex-types.bin", report = report.RootElement.Clone() };
                    });
            }
            catch (AggregateException error) { throw error.InnerExceptions[0]; }
            Console.WriteLine(JsonSerializer.Serialize(new { mode = "materials-folder", tiles = entriesList.Count, elapsed_seconds = samplingStarted.Elapsed.TotalSeconds }));
            File.WriteAllText(Path.Combine(args[1], "material-sampling-index.json"), JsonSerializer.Serialize(new { version = 1, overview = "material-sampling.json", tiles }, new JsonSerializerOptions { WriteIndented = true }));
            return 0;
        }
        if (args.Length >= 4 && args[3] == "--materials")
        {
            if (args.Length != 5) throw new ArgumentException("--materials requires exactly one existing ATLAS3D1 mesh path.");
            return terrain.SampleMaterials(args[1], args[4]);
        }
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
        var shard = args.FirstOrDefault(v => v.StartsWith("--shard=", StringComparison.Ordinal));
        var selector = args.Skip(3).FirstOrDefault(v => v != "--stream" && !v.StartsWith("--shard=", StringComparison.Ordinal));
        var files = Directory.GetFiles(terrain.cache, "compiled-batch-*.optoctrees").OrderBy(p => p).ToArray();
        if (selector != null) files = selector.Split(';').Select(value => { var xyz = value.Split(',').Select(int.Parse).ToArray(); return Path.Combine(terrain.cache, $"compiled-batch-{xyz[0]}-{xyz[1]}-{xyz[2]}.optoctrees"); }).ToArray();
        if (shard != null)
        {
            var parts = shard[8..].Split('/').Select(int.Parse).ToArray();
            if (parts.Length != 2 || parts[1] < 1 || parts[1] > 8 || parts[0] < 0 || parts[0] >= parts[1]) throw new ArgumentException("Invalid terrain worker shard.");
            // Separate processes isolate the game's static mesher state. Striding the
            // sorted files lets the coordinator restore the original global order.
            files = files.Where((_, i) => i % parts[1] == parts[0]).ToArray();
        }
        long total = 0; int completed = 0;
        foreach (var file in files)
        {
            var xyz = Path.GetFileNameWithoutExtension(file)[15..].Split('-').Select(int.Parse).ToArray();
            var batch = terrain.Batch(xyz[0], xyz[1], xyz[2]);
            var output = Path.Combine(args[1], $"batch-{xyz[0]}-{xyz[1]}-{xyz[2]}.atlasmesh");
            using (var writer = new BinaryWriter(new FileStream(output, FileMode.Create, FileAccess.Write, FileShare.Read, 1024 * 1024)))
            {
                writer.Write(Encoding.ASCII.GetBytes("ATLASM01")); writer.Write(0L); long count = 0;
                for (int x = 0; x < 5; x++) for (int y = 0; y < 5; y++) for (int z = 0; z < 5; z++)
                        {
                            var nodes = batch[x * 25 + y * 5 + z]; if (nodes == null) continue;
                            // Uniform trees can still have a surface on a neighbouring-tree boundary.
                            if (nodes.Length == 4)
                            {
                                bool solid = Solid(nodes[0], nodes[1]); bool same = true;
                                foreach (var d in NeighbourTrees)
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
