import json
def q(n,c,u,v,m): return {"name":n,"shape":{"quad":{"corner":c,"u":u,"v":v}},"material":m}
def lamp(x): return {"name":"lamp","shape":{"sphere":{"center":[x,0.0,0.3],"radius":0.012}},"material":"lamp"}
X=-0.15; Y0,Y1,Z0,Z1=-0.05,0.05,0.02,0.1; B=3.0
for view in ["mirror","glass"]:
  for real in [True,False]:
    o=[{"name":"floor","shape":{"plane":{}},"material":"floor"}]
    if real: o+=[q("thrower",[X,Y0,Z0],[0,Y1-Y0,0],[0,0,Z1-Z0],"silver"), lamp(0.25)]
    else: # the lamp's mirror image, seen through a hole
      o+=[q("low",[X,-B,-1],[0,2*B,0],[0,0,1+Z0],"black"),q("high",[X,-B,Z1],[0,2*B,0],[0,0,B],"black"),
          q("near",[X,-B,Z0],[0,B+Y0,0],[0,0,Z1-Z0],"black"),q("far",[X,Y1,Z0],[0,B-Y1,0],[0,0,Z1-Z0],"black"), lamp(2*X-0.25)]
    o.append(q("shield",[0.1,-B,0.0],[0,2*B,0],[0,0,0.19],"black"))
    if view=="mirror":
      cam={"eye":[-0.03,-0.45,0.06],"target":[-0.03,0.2,0.13]}
      o+=[q("shown",[-0.23,0.2,0.05],[0.4,0,0],[0,-0.12,0.2],"silver")]
    else:
      cam={"eye":[-0.03,-0.45,0.35],"target":[-0.03,-0.02,0.0]}
      o+=[{"name":"ball","shape":{"sphere":{"center":[-0.03,-0.26,0.2],"radius":0.05}},"material":"flint"}]
    s={"film":{"width":96,"height":54,"samples":256,"adaptive":False,"denoise":False},"camera":{"focal_mm":35 if view=="mirror" else 40,"f_number":16,"views":[cam]},
       "sky":{"even":{"nits":0}},"materials":{"floor":{"matte":{"color":0.6}},"black":{"matte":{"color":0.0}},"silver":{"metal":{"kind":"silver"}},"flint":{"glass":{"kind":"flint"}},"lamp":{"light":{"light":{"nits":300000}}}},"objects":o}
    json.dump(s,open(f"patch-{view}-{'real' if real else 'known'}.json","w"),indent=1)
