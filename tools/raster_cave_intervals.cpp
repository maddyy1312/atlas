// Offline triangle rasterizer for AssetStudio-exported Subnautica Mini2 meshes.
// No game code is executed. Array rows run from minimum to maximum world Z.
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <limits>
#include <sstream>
#include <string>
#include <unordered_map>
#include <vector>
using namespace std;
struct V {double x,y,z;};
static const int W=1024;
static const float missing=numeric_limits<float>::quiet_NaN();
static long long key(int x,int y,int z){return ((long long)x<<40)|((long long)y<<20)|z;}
static int objindex(const string& s){return stoi(s.substr(0,s.find('/')))-1;}
static int normindex(const string& s){auto p=s.rfind('/');if(p==string::npos||p+1>=s.size())return -1;return stoi(s.substr(p+1))-1;}
int main(int argc,char**argv){
 if(argc!=4){cerr<<"Usage: rasterizer mesh-list.txt cave-batches.tsv output-dir\n";return 2;}
 const array<string,6>names={"islands","surface","jellyshroom","lost-river","ilz","lava-lakes"};
 vector<vector<pair<float,bool>>> hits(W*W);
 array<vector<float>,6>height;for(auto&v:height)v.assign(W*W,missing);
 unordered_map<long long,int>layers;ifstream tags(argv[2]);int x,y,z,l;
 while(tags>>x>>y>>z>>l)layers[key(x,y,z)]=l;
 ifstream list(argv[1]);string path;uint64_t meshes=0,triangles=0,upward=0,samples=0;double vmin[3]={1e9,1e9,1e9},vmax[3]={-1e9,-1e9,-1e9};
 while(getline(list,path)){
  string name=filesystem::path(path).stem().string();int cx,cy,cz;
  if(sscanf(name.c_str(),"Chunk-%d-%d-%d",&cx,&cy,&cz)!=3){cerr<<"Invalid chunk name "<<name;return 3;}
  ifstream f(path);if(!f){cerr<<"Unreadable "<<path;return 4;}
  vector<V>verts,norms;string line;
  while(getline(f,line)){
   istringstream in(line);string kind;in>>kind;
   if(kind=="v"){
    V v;in>>v.x>>v.y>>v.z;
    // AssetStudio's OBJ conversion negates Unity X. MiniWorld coordinates are 1/4 world scale.
    v={cx*32.0-v.x,(cy*32.0+v.y)*4.0-3040.0,cz*32.0+v.z};
    verts.push_back(v);double a[3]={v.x*4-2048,v.y,v.z*4-2048};for(int j=0;j<3;j++){vmin[j]=min(vmin[j],a[j]);vmax[j]=max(vmax[j],a[j]);}
   }else if(kind=="vn"){V v;in>>v.x>>v.y>>v.z;norms.push_back(v);}
   else if(kind=="f"){
    string a,b,c;in>>a>>b>>c;int ia=objindex(a),ib=objindex(b),ic=objindex(c);
    if(ia<0||ib<0||ic<0||ia>=verts.size()||ib>=verts.size()||ic>=verts.size()){cerr<<"Bad face";return 5;}
    V va=verts[ia],vb=verts[ib],vc=verts[ic];triangles++;
    int na=normindex(a),nb=normindex(b),nc=normindex(c);bool upward_face=false,downward_face=false;
    if(na>=0&&nb>=0&&nc>=0&&na<norms.size()&&nb<norms.size()&&nc<norms.size()){double ny=norms[na].y+norms[nb].y+norms[nc].y;upward_face=ny>0.03;downward_face=ny< -0.03;}
    if(upward_face)upward++;
    double det=(vb.z-vc.z)*(va.x-vc.x)+(vc.x-vb.x)*(va.z-vc.z);if(abs(det)<1e-12)continue;
    int loX=max(0,(int)ceil(min({va.x,vb.x,vc.x})-.5)),hiX=min(W-1,(int)floor(max({va.x,vb.x,vc.x})-.5));
    int loZ=max(0,(int)ceil(min({va.z,vb.z,vc.z})-.5)),hiZ=min(W-1,(int)floor(max({va.z,vb.z,vc.z})-.5));
    for(int iz=loZ;iz<=hiZ;iz++)for(int ix=loX;ix<=hiX;ix++){
     double px=ix+.5,pz=iz+.5;
     double u=((vb.z-vc.z)*(px-vc.x)+(vc.x-vb.x)*(pz-vc.z))/det;
     double v=((vc.z-va.z)*(px-vc.x)+(va.x-vc.x)*(pz-vc.z))/det;
     if(u<-.000001||v<-.000001||u+v>1.000001)continue;
     float h=u*va.y+v*vb.y+(1-u-v)*vc.y;int idx=iz*W+ix;samples++; if(upward_face||downward_face)hits[idx].push_back({h,upward_face});
     if(isnan(height[1][idx])||h>height[1][idx])height[1][idx]=h;
     if(h>=0&&(isnan(height[0][idx])||h>height[0][idx]))height[0][idx]=h;
     if(upward_face){int bx=ix/40,by=(int)floor((h+3040.0)/160.0),bz=iz/40;auto found=layers.find(key(bx,by,bz));
      if(found!=layers.end()){auto&value=height[found->second][idx];if(isnan(value)||h>value)value=h;}
     }
    }
   }
  }
  meshes++;if(meshes%500==0)cerr<<meshes<<" meshes, "<<triangles<<" triangles\n";
 }
 filesystem::create_directories(argv[3]);
 uint32_t offset=0; vector<uint32_t> offsets; vector<float> intervals;
 for(auto &column:hits){
  offsets.push_back(offset); sort(column.begin(),column.end(),[](auto a,auto b){return a.first<b.first;});
  vector<pair<float,bool>> unique;
  for(auto hit:column) if(unique.empty() || hit.first-unique.back().first>0.5) unique.push_back(hit);
  for(size_t i=0;i+1<unique.size();i++) {
   auto floor=unique[i],ceiling=unique[i+1];
   if(floor.second && !ceiling.second && ceiling.first-floor.first>=2.0) {
    intervals.push_back(floor.first);intervals.push_back(ceiling.first);offset++;
   }
  }
 }
 offsets.push_back(offset);
 ofstream oi(filesystem::path(argv[3])/"cave-interval-offsets.bin",ios::binary);oi.write((char*)offsets.data(),offsets.size()*4);
 ofstream ov(filesystem::path(argv[3])/"cave-intervals.bin",ios::binary);ov.write((char*)intervals.data(),intervals.size()*4);
 cerr<<offset<<" enclosed floor/ceiling intervals\n";
 ofstream out(filesystem::path(argv[3])/"cave-interval-stats.json");
 out<<"{\"mesh_count\":"<<meshes<<",\"triangles\":"<<triangles<<",\"upward_triangles\":"<<upward<<",\"triangle_pixel_hits\":"<<samples<<",\"world_vertex_min\":["<<vmin[0]<<","<<vmin[1]<<","<<vmin[2]<<"],\"world_vertex_max\":["<<vmax[0]<<","<<vmax[1]<<","<<vmax[2]<<"]}";
}
