// prototype of the asm sim. d is relative to far vapour (far field = 1), attached = -1. weather per frame from a file.
#include <immintrin.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#define N 1664
static float D0[N*N]__attribute__((aligned(64))),D1[N*N]__attribute__((aligned(64))),b[N*N]__attribute__((aligned(64))),c[N*N]__attribute__((aligned(64))),T[N*N]__attribute__((aligned(64)));
static int lst[200000];static float nb[200000*16]__attribute__((aligned(64))),nc[200000*16]__attribute__((aligned(64))),nd[200000*16]__attribute__((aligned(64)));static __mmask16 am[200000];
#define V __m512
#define S(x) _mm512_set1_ps(x)
int main(int ac,char**av){ // out weather.f32 (nf x 8: steps rho beta alpha theta kappa mu gamma) noise rmax
  char*out=av[1];FILE*w=fopen(av[2],"rb");float sg=atof(av[3]);int rmax=atoi(av[4]);static float W[20000][9];int nf=fread(W,36,20000,w);
  int C=N/2;float*d=D0,*dn=D1;for(int i=0;i<N*N;i++)D0[i]=D1[i]=1,T[i]=1e9;
  for(int j=-2;j<=2;j++)for(int i=-2;i<=2;i++)if(abs(i+j)<=2){int p=(C+j)*N+C+i;D0[p]=D1[p]=-1;c[p]=1;T[p]=0;}
  int R=2;long tot=0,lr=0;float acc=0;V io=_mm512_setr_ps(0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15);
  int off[6]={1,-1,N,-N,1-N,N-1};
  int f;for(f=0;f<nf&&R<rmax;f++){float*q=W[f];float rho=q[1];acc+=q[0];
   for(;acc>=1;acc-=1){tot++;
    int L=R+R/4+50;if(L>C-20)L=C-20;int nl=0;
    for(int j=C-L;j<=C+L;j++){int i0=C-L,i1=C+L,jj=j-C;if(jj>0)i1-=jj;else i0-=jj;
      for(int i=i0&~15;i<=i1;i+=16){int p=j*N+i;V x=_mm512_load_ps(d+p);__mmask16 kc=_mm512_movepi32_mask(_mm512_castps_si512(x));
        if(kc==0xffff){_mm512_store_ps(dn+p,x);continue;}
        V m=x;__mmask16 ko=0;
        for(int k=0;k<6;k++){V y=_mm512_loadu_ps(d+p+off[k]);__mmask16 kk=_mm512_movepi32_mask(_mm512_castps_si512(y));ko|=kk;m=_mm512_add_ps(m,_mm512_mask_mov_ps(y,kk,x));}
        m=_mm512_mul_ps(m,S(1/7.f));m=_mm512_mask_mov_ps(m,kc,S(-1));_mm512_store_ps(dn+p,m);
        if(ko&~kc)lst[nl++]=p;}}
    V be1=S(q[2]*q[8]),be=S(q[2]),al=S(q[3]),th=S(q[4]/rho),ka=S(q[5]),mu=S(q[6]),ga=S(q[7]),one=S(1);
    for(int l=0;l<nl;l++){int p=lst[l];V x=_mm512_load_ps(dn+p);__mmask16 kc=_mm512_movepi32_mask(_mm512_castps_si512(x));V n=S(0),sd=_mm512_max_ps(x,S(0));
      for(int k=0;k<6;k++){V y=_mm512_loadu_ps(dn+p+off[k]);__mmask16 kk=_mm512_movepi32_mask(_mm512_castps_si512(y));n=_mm512_mask_add_ps(n,kk,n,one);sd=_mm512_mask_add_ps(sd,~kk,sd,y);}
      __mmask16 kb=_mm512_cmp_ps_mask(n,S(.5),_CMP_GT_OQ)&~kc;
      V B=_mm512_load_ps(b+p),Cc=_mm512_load_ps(c+p);V dr=_mm512_mul_ps(x,S(rho));
      V B1=_mm512_fmadd_ps(_mm512_sub_ps(one,ka),dr,B),C1=_mm512_fmadd_ps(ka,dr,Cc);
      __m512i h=_mm512_mullo_epi32(_mm512_add_epi32(_mm512_set1_epi32(p),_mm512_cvtps_epi32(io)),_mm512_set1_epi32(0x9e3779b1));h=_mm512_xor_epi32(h,_mm512_srli_epi32(h,15));h=_mm512_mullo_epi32(h,_mm512_set1_epi32(0x85ebca6b));h=_mm512_srli_epi32(h,8);
      V hf=_mm512_fmadd_ps(_mm512_cvtepi32_ps(h),S(sg*2/16777216.f),S(1-sg));
      V bh=_mm512_mul_ps(B1,hf);
      __mmask16 k2=_mm512_cmp_ps_mask(n,S(2.5),_CMP_LT_OQ),k4=_mm512_cmp_ps_mask(n,S(3.5),_CMP_GT_OQ),k3=~(k2|k4);
      __mmask16 at=(k2&_mm512_cmp_ps_mask(bh,_mm512_mask_mov_ps(be,_mm512_cmp_ps_mask(n,S(1.5),_CMP_LT_OQ),be1),_CMP_GE_OQ))|(k3&(_mm512_cmp_ps_mask(bh,one,_CMP_GE_OQ)|(_mm512_cmp_ps_mask(sd,th,_CMP_LT_OQ)&_mm512_cmp_ps_mask(bh,al,_CMP_GE_OQ))))|k4;
      at&=kb;am[l]=at;
      V me=_mm512_fmadd_ps(mu,B1,_mm512_mul_ps(ga,C1));V X=_mm512_div_ps(me,S(rho));
      V B2=_mm512_mul_ps(B1,_mm512_sub_ps(one,mu)),C2=_mm512_mul_ps(C1,_mm512_sub_ps(one,ga));
      B2=_mm512_mask_mov_ps(B2,at,S(0));C2=_mm512_mask_add_ps(C2,at,C1,B1);X=_mm512_mask_mov_ps(X,at,S(-1));
      _mm512_store_ps(nb+l*16,_mm512_mask_mov_ps(B,kb,B2));_mm512_store_ps(nc+l*16,_mm512_mask_mov_ps(Cc,kb,C2));_mm512_store_ps(nd+l*16,_mm512_mask_mov_ps(x,kb,X));}
    for(int l=0;l<nl;l++){int p=lst[l];_mm512_store_ps(b+p,_mm512_load_ps(nb+l*16));_mm512_store_ps(c+p,_mm512_load_ps(nc+l*16));_mm512_store_ps(dn+p,_mm512_load_ps(nd+l*16));
      if(am[l]){_mm512_mask_store_ps(T+p,am[l],S(f));int j=p/N-C;for(int m=am[l];m;m&=m-1){int i=p%N+__builtin_ctz(m)-C;int r=abs(i);if(abs(j)>r)r=abs(j);if(abs(i+j)>r)r=abs(i+j);if(r>R)R=r;}}}
    float*t=d;d=dn;dn=t;}
   {static FILE*rf;if(!rf)rf=fopen("radius.txt","w");fprintf(rf,"%d\n",R);}
   if(f%240==239)fprintf(stderr,"%d:%d ",(f+1)/30,R);
  }
  fprintf(stderr," R %d steps %ld frame %d\n",R,tot,f);
  FILE*o=fopen(out,"wb");fwrite(d,4,N*N,o);fwrite(b,4,N*N,o);fwrite(c,4,N*N,o);fwrite(T,4,N*N,o);fclose(o);fflush(0);
}
