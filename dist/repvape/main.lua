-- repvape build (generated; do not edit)
local wx,jz,rx,iy,jx,ez=string.byte,string.char,table.concat,table.unpack,table.create,math.floor
local rz="we<[&3G^2LUVM{)_@$Z*Yoq4g:a9].Op60#?i1>BWQsNzjIRmcAD-u+Ch(}b/~tn"
local fk={64,53,211,129,106,138,247,62,30,59,220,79,223,191,78,202,21,8,155,28,7,192,194,130,198,243,169,129,166,190,188,70}
local zy={"RCo2N.qgwmA(ccbwzR39_q&@gt:4$N.0D]U^+o:ZO>RBO(*w3RA.>pz^uDa(3WsD?u$W2(>Q.L4$t>.&&N3/sA1Wm(IMe3<U>2Mc&9/${^o.(O(0@ht1~(.jW)pbh~#V3mZ.o*w_>>D)4#[A.+B)2UiMAmisL>2i<U:$(4gC(~0@m.bB~hiRQj0BMAL.Gn$}1ap[4A~Bz3IWW#[]1{C*w6g2<tNuRazoo9+2IcLI?1_MA9Uq9mR*GBp9smte.])?nj_oMiiW/0b_29uq<~z^c<ZDu>>LW>^6:gs]m$>Z?6pUU(QL[~BL-3**{hR?DIWu_Ze@~]#e*:/sj~R1U}/i[&4L@Vps2Zohb*UL1YUu6hI1t~o///sq-/2IDZ6^#V*2<.z(-2s{>12)CG/)C0@n<b#$MCMg$CL6YzB*Lhe2h2Y&*Gm}A]c<}p$n1#Qc0N3zuhCLbeDz>o@(]+91g/2)/a22OtzQhcp34[N.Rs#Wtgs{-RU6CMBAUm-CDm)(jqhZq*)W$#4D0L4/}0+mW06**$~NDM}/_e0DO6q1.qhg1uaNj-U@V(b(}B+&:@ih}M~o[1iO1t{)z9*~I~YOC.^n?R)h&s1q)Ds6eWR?UbCA$#96h>-uRUj{cp^W>-3M?+qb@]W&c#CDa)/h*+0~]I>z<1Cj+3La)}^Z[^UM(4$I:q2(Cu{DtGGG>3m:)mz.+IbQnwDUUe.4*QD1sOgV4]#}AiUWzhDN)B&N<0m{Gc_{#W3i}+(C@<UAc4{iD:_-}[cc/t4?GODUIuAsD^3L{s*IpU1hBiW/}#mqosOBYV]/iA2:[jc+{*n#jAC-4sW"}
local function iq()
 local vk=rx(zy)
 local fx=#vk
 local dz=jx(256,0)
 for tq=1,64 do dz[wx(rz,tq)]=tq-1 end
 local h=jx(ez(fx*3/4)+3,0)
 local ny=0
 local zx=1
 while zx<=fx do
  local r=dz[wx(vk,zx)] or 0
  local ek=dz[wx(vk,zx+1)] or 0
  local bx=dz[wx(vk,zx+2)] or 0
  local tz=dz[wx(vk,zx+3)] or 0
  local b=fx-zx+1
  ny=ny+1 h[ny]=(r*4+ez(ek/16))%256
  if b>=3 then ny=ny+1 h[ny]=((ek%16)*16+ez(bx/4))%256 end
  if b>=4 then ny=ny+1 h[ny]=((bx%4)*64+tz)%256 end
  zx=zx+4
 end
 local zk=jx(256,0)
 for tq=0,255 do zk[tq+1]=tq end
 local kx=0
 local sy=fk
 for tq=0,255 do
  kx=(kx+zk[tq+1]+sy[(tq%#sy)+1])%256
  p=zk[tq+1] zk[tq+1]=zk[kx+1] zk[kx+1]=p
 end
 tq=0 kx=0
 for bk=1,ny do
  tq=(tq+1)%256
  kx=(kx+zk[tq+1])%256
  p=zk[tq+1] zk[tq+1]=zk[kx+1] zk[kx+1]=p
  h[bk]=bit32.bxor(h[bk],zk[(zk[tq+1]+zk[kx+1])%256+1])
 end
 local ok=jx(4096,0)
 local ik=1
 local uy={}
 local cy=0
 local fz=jx(2048,0)
 local yx=0
 local function uq(j)
  yx=yx+1 fz[yx]=j
  if yx==2048 then cy=cy+1 uy[cy]=jz(iy(fz,1,yx)) yx=0 end
 end
 local oz=1
 while oz<=ny do
  local zq=h[oz] oz=oz+1
  local bk=1
  for v=0,7 do
   if oz>ny then break end
   if ez(zq/bk)%2==1 then
    local j=h[oz] oz=oz+1
    ok[ik]=j ik=ik%4096+1 uq(j)
   else
    local ix=h[oz]
    local iz=h[oz+1]
    oz=oz+2
    local mq=ix+iz*256
    local az=ez(mq/16)+1
    local py=mq%16+3
    for bq=1,py do
     local n=(ik-az-1)%4096+1
     local j=ok[n]
     ok[ik]=j ik=ik%4096+1 uq(j)
    end
   end
   bk=bk*2
  end
 end
 if yx>0 then cy=cy+1 uy[cy]=jz(iy(fz,1,yx)) end
 return rx(uy)
end
local yk=iq()
local ex=loadstring or load
local lz,c=ex(yk,"repvape")
if not lz then error(c) end
return lz()
