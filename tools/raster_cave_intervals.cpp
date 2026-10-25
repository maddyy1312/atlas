// Rasterize Mini2 OBJ exports or full terrain ATLASM01 world-space triangles.
// Array rows run from minimum to maximum world Z; binary streams are little-endian.
#include "terrain_mesh_io.h"
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <limits>
#include <iomanip>
#include <sstream>
#include <string>
#include <unordered_map>
#include <vector>
using namespace std;
struct V {double x,y,z;};
static int W=1024;
static const float missing=numeric_limits<float>::quiet_NaN();
static long long key(int x,int y,int z){return ((long long)x<<40)|((long long)y<<20)|z;}
// JSON escaping keeps acknowledgment paths exact even for unusual filenames.
static string jsonPath(const string &value){
 ostringstream out;out<<'"';for(unsigned char c:value){
  if(c=='"'||c=='\\')out<<'\\'<<c;
  else if(c<32)out<<"\\u"<<hex<<setw(4)<<setfill('0')<<int(c)<<dec;
  else out<<c;
 }out<<'"';return out.str();
}
int main(int argc,char**argv){
 if(argc!=4 && argc!=5){cerr<<"Usage: rasterizer mesh-list.txt cave-batches.tsv output-dir [1024|2048|4096]\n";return 2;}
 if(argc==5){try{size_t end;W=stoi(argv[4],&end);if(argv[4][end]!='\0')return 2;}catch(...){return 2;}}
 if(W!=1024 && W!=2048 && W!=4096){cerr<<"Unsupported terrain resolution";return 2;}
 const double rasterScale=W/1024.0,pixelMetres=4096.0/W;
 const array<string,6>names={"islands","surface","jellyshroom","lost-river","ilz","lava-lakes"};
 vector<vector<pair<float,bool>>> hits(W*W);
 unordered_map<long long,int>layers;ifstream tags(argv[2]);if(!tags){cerr<<"Unreadable layer tags";return 4;}int x,y,z,l;
 while(tags>>x>>y>>z>>l){if(l<0||l>=6){cerr<<"Invalid layer";return 5;}layers[key(x,y,z)]=l;}
 bool streaming=string(argv[1])=="-";ifstream list;if(!streaming){list.open(argv[1]);if(!list){cerr<<"Unreadable mesh list";return 4;}}istream &meshList=streaming?cin:list;string path;uint64_t meshes=0,triangles=0,upward=0,samples=0;double vmin[3]={1e9,1e9,1e9},vmax[3]={-1e9,-1e9,-1e9};
 auto rasterize = [&](V va,V vb,V vc,bool upward_face, bool downward_face) {
    triangles++;
    if(upward_face)upward++;
    double det=(vb.z-vc.z)*(va.x-vc.x)+(vc.x-vb.x)*(va.z-vc.z);if(abs(det)<1e-12)return;
    int loX=max(0,(int)ceil(min({va.x,vb.x,vc.x})-.5)),hiX=min(W-1,(int)floor(max({va.x,vb.x,vc.x})-.5));
    int loZ=max(0,(int)ceil(min({va.z,vb.z,vc.z})-.5)),hiZ=min(W-1,(int)floor(max({va.z,vb.z,vc.z})-.5));
    for(int iz=loZ;iz<=hiZ;iz++)for(int ix=loX;ix<=hiX;ix++){
     double px=ix+.5,pz=iz+.5;
     double u=((vb.z-vc.z)*(px-vc.x)+(vc.x-vb.x)*(pz-vc.z))/det;
     double v=((vc.z-va.z)*(px-vc.x)+(va.x-vc.x)*(pz-vc.z))/det;
     if(u<-.000001||v<-.000001||u+v>1.000001)continue;
     float h=u*va.y+v*vb.y+(1-u-v)*vc.y;int idx=iz*W+ix;samples++; if(upward_face||downward_face)hits[idx].push_back({h,upward_face});

    }
 };
 while(getline(meshList,path)){
  // Full meshes already carry Unity world coordinates: never apply OBJ handedness or Mini2 scale.
  if(filesystem::path(path).extension()==".atlasmesh") {
   try{read_terrain_triangles(path,[&](const float* values){
    V triangle[3];for(int j=0;j<3;j++){double a[3]={values[j*3],values[j*3+1],values[j*3+2]};for(int k=0;k<3;k++){vmin[k]=min(vmin[k],a[k]);vmax[k]=max(vmax[k],a[k]);}triangle[j]={(a[0]+2048)/pixelMetres,a[1],(a[2]+2048)/pixelMetres};}
    double ny=values[9]+values[10]+values[11];rasterize(triangle[0],triangle[1],triangle[2],ny>0.03,ny< -0.03);
   });}catch(const exception& e){cerr<<e.what();return 5;}
   meshes++;if(streaming)cout<<"{\"consumed\":"<<jsonPath(path)<<"}"<<endl;continue;
  }
  string name=filesystem::path(path).stem().string();int cx,cy,cz;
  if(sscanf(name.c_str(),"Chunk-%d-%d-%d",&cx,&cy,&cz)!=3){cerr<<"Invalid chunk name "<<name;return 3;}
  ifstream f(path);if(!f){cerr<<"Unreadable "<<path;return 4;}
  vector<V>verts,norms;string line;
  while(getline(f,line)){
   const char* text=line.c_str();while(*text==' '||*text=='\t')text++;
   if(line.size()>2&&text[0]=='v'&&(text[1]==' '||text[1]=='\t')){text+=2;V v;v.x=terrain_number(text);v.y=terrain_number(text);v.z=terrain_number(text);
    v={(cx*32.0-v.x)*rasterScale,(cy*32.0+v.y)*4.0-3040.0,(cz*32.0+v.z)*rasterScale};verts.push_back(v);double a[3]={v.x*pixelMetres-2048,v.y,v.z*pixelMetres-2048};for(int j=0;j<3;j++){vmin[j]=min(vmin[j],a[j]);vmax[j]=max(vmax[j],a[j]);}
   }else if(line.size()>3&&text[0]=='v'&&text[1]=='n'&&(text[2]==' '||text[2]=='\t')){text+=3;V v;v.x=terrain_number(text);v.y=terrain_number(text);v.z=terrain_number(text);norms.push_back(v);}
   else if(line.size()>2&&text[0]=='f'&&(text[1]==' '||text[1]=='\t')){text+=2;int ids[3],ns[3];for(int j=0;j<3;j++){
    ids[j]=terrain_index(text);ns[j]=-1;const char* token=text;terrain_token_end(text);const char* slash=nullptr;for(const char* q=token;q<text;q++)if(*q=='/')slash=q;
    if(slash&&slash+1<text){const char* normal=slash+1;ns[j]=terrain_index(normal);}
    if(ids[j]>=int(verts.size())){cerr<<"Bad face";return 5;}
   }
   double ny=0;if(ns[0]>=0&&ns[1]>=0&&ns[2]>=0&&ns[0]<int(norms.size())&&ns[1]<int(norms.size())&&ns[2]<int(norms.size()))ny=norms[ns[0]].y+norms[ns[1]].y+norms[ns[2]].y;
   rasterize(verts[ids[0]],verts[ids[1]],verts[ids[2]],ny>0.03,ny< -0.03);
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
 if(!oi||!ov){cerr<<"Cannot write cave output";return 6;}
 cerr<<offset<<" enclosed floor/ceiling intervals\n";
 ofstream out(filesystem::path(argv[3])/"cave-interval-stats.json");
 out<<"{\"mesh_count\":"<<meshes<<",\"triangles\":"<<triangles<<",\"upward_triangles\":"<<upward<<",\"triangle_pixel_hits\":"<<samples<<",\"world_vertex_min\":["<<vmin[0]<<","<<vmin[1]<<","<<vmin[2]<<"],\"world_vertex_max\":["<<vmax[0]<<","<<vmax[1]<<","<<vmax[2]<<"]}";
 if(!out){cerr<<"Cannot write raster statistics";return 6;}
}
