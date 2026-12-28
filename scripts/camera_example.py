"""Rebuild the bundled CLI batch. All geometry is created by agent-render."""
import json
from math import cos, radians, sin
from pathlib import Path

steps = []


def step(command, **args):
    steps.append(dict(command=command, args=args))


def part(kind, name, xyz, finish, **opts):
    color, metallic, roughness = finish
    step("create", kind=kind, name=name, position=xyz, color=color, metallic=metallic,
         roughness=roughness, parent="camera_body", **opts)


def box(name, xyz, size, finish, b=.018, **opts):
    part("cube", name, xyz, finish, size=size, bevel=b, **opts)


def disc(name, xyz, r, h, finish, b=.005, front=True, **opts):
    part("cylinder", name, xyz, finish, radius=r, height=h,
         rotation=[90 if front else 0, 0, 0], bevel=b, **opts)


def ring(name, xyz, radius, thickness, finish):
    part("torus", name, xyz, finish, radius=radius, tube=thickness, rotation=[90, 0, 0])


def ridges(name, x, y, z, radius, count, depth, width, finish, front):
    for i in range(count):
        a = 360 * i / count
        u, v = round(radius * cos(radians(a)), 5), round(radius * sin(radians(a)), 5)
        if front:
            pos, size, angles = [x + u, y + v, z], [.018, width, depth], [0, 0, a]
        else:
            pos, size, angles = [x + u, y, z - v], [.012, depth, width], [0, a, 0]
        if i == 0:
            box(name, pos, size, finish, .004, rotation=angles)
        else:
            step("copy", target=name, name=f"{name}_{i}", position=pos, rotation=angles)


alloy = ("#e0d7be", .79, .30)
trim = ("#e5e6e1", .92, .19)
dark = ("#202329", .66, .29)
ink = ("#121621", .1, .48)
teal = ("#16555b", .12, .57)
orange = ("#f45d1c", .28, .27)
glass = ("#102a39", .64, .13)
step("reset", confirm=True)
step("create", kind="group", name="camera_body")
box("chassis", [0,.88,0], [3.04,1.75,.85], dark, .125)
box("shell", [0,.77,0], [3.08,1.24,.885], teal, .095)
box("top_plate", [0,1.565,0], [3.09,.397,.9], alloy, .075)
box("base_plate", [0,.09,0], [3.08,.165,.89], alloy, .061)
box("top_gasket", [0,1.362,0], [3.042,.03,.86], ink, .01)
box("grip", [-1.208,.767,.44], [.473,1.17,.226], ink, .108)
for i in range(8):
    box(f"grip_{i}", [-1.357+i*.042,.77,.551], [.02,1.013,.021], dark, .009)
box("finder", [1.042,1.571,.462], [.621,.295,.106], dark, .046)
box("finder_rim", [1.042,1.571,.514], [.531,.23,.036], trim, .017)
box("finder_window", [1.042,1.571,.537], [.49,.195,.04], glass, .019, coat=.7)
box("sensor", [.554,1.574,.456], [.167,.162,.052], ink, .024)
box("flash", [-.915,1.573,.459], [.823,.216,.064], dark, .03)
box("flash_glass", [-.915,1.573,.491], [.753,.166,.029], trim, .014)
for i in range(20):
    box(f"prism_{i}", [-1.25+.035*i,1.573,.51], [.017,.138,.019], alloy, .007)
for j,(x,r,h) in enumerate([(-1.12,.239,.158),(-.507,.15,.108),(.929,.267,.148)]):
    disc(f"washer{j}", [x,1.758,0], r+.016, .043, dark, .01, False)
    disc(f"wheel{j}", [x,1.78+h/2,0], r,h,alloy,.012,False)
    ridges(f"edge{j}", x,1.78+h/2,0,r,44,h-.03,.016,dark,False)
    disc(f"button{j}", [x,1.78+h,0], r*.78,.025,orange if j==1 else dark,.01,False)
    if j != 1:
        box(f"tick{j}",[x,1.798+h,.114],[.02,.011,.112],trim,.004)
for side in [-1,1]:
    box(f"lug{side}", [1.555*side,1.25,0],[.194,.142,.127],alloy,.045)
    ring(f"strap{side}", [1.618*side,1.19,0],.103,.021,trim)

x,y = .105,.813
for i,(z,r,h,finish) in enumerate([
    (.458,.715,.135,ink),(.537,.691,.077,trim),(.62,.648,.13,dark),
    (.704,.639,.043,orange),(.748,.631,.055,ink),(.879,.657,.221,dark),
    (1.01,.622,.067,ink),(1.065,.594,.056,alloy),(1.112,.589,.058,dark),
    (1.142,.537,.026,ink)]):
    disc(f"lens_{i}",[x,y,z],r,h,finish,.012)
ridges("focus", x,y,.879,.657,96,.188,.024,ink,True)
for i in range(4):
    ring(f"thread_{i}", [x,y,1.151],.502-i*.035,.012,dark)
ring("front_trim",[x,y,1.14],.574,.008,trim)
ring("glass_rim",[x,y,1.157],.342,.019,ink)
part("sphere","glass",[x,y,1.147],glass,scale=[.667,.667,.148], coat=1,coat_roughness=.06)
for i in range(16):
    a = i*22.5
    box(f"index{i}",[x+.614*cos(radians(a)), y+.614*sin(radians(a)),1.044],
        [.018,.036 if i%4==0 else .013,.009], orange if i==4 else alloy,.003,rotation=[0,0,a])
disc("pilot",[.951,1.14,.461],.098,.056,trim)
disc("pilot_light",[.951,1.14,.493],.073,.025,orange,emission="#f85a09",emission_strength=.53)
for i,h in enumerate([.121,.209,.168]):
    box(f"mark{i}",[.963+.081*i,.458+h*.5,.45],[.049,h,.029],alloy,.013,rotation=[0,0,-18])
for i in range(2):
    disc(f"screw{i}", [1.334,.299+i*.909,.448],.044,.018,trim)
    box(f"slot{i}",[1.334,.299+i*.909,.46],[.059,.013,.009],ink,.003,rotation=[0,0,33+i*71])
step("create", kind="plane", name="floor", size=[120,120], color="#aebbc3", roughness=.67)
step("set", target="environment", color="#cedaef",strength=.41)
for name,pos,size,power,color in [
    ("softbox",[-3.9,5,3.5],[4,3],530,"#fff0dd"),
    ("strip",[3.6,3.9,1.8],[.95,4],265,"#e3f5ff"),
    ("rim",[1.5,4,-3.5],[3,2],475,"#fff4dc")]:
    step("create", kind="area_light", name=name, position=pos, look_at=[0,.8,.22],
         color=color, size=size, power=power)
step("create", kind="camera", name="product", position=[3.82,3.32,7.34],
     look_at=[0,.92,.196], fov=19.8)
step("render", width=1440, height=960, samples=64, out="camera.png")
assert len(steps) <= 512
out = Path(__file__).resolve().parents[1] / "examples" / "camera.json"
out.parent.mkdir(exist_ok=True)
out.write_text('{"compact":true,"steps":[\n' + ',\n'.join(json.dumps(s, separators=(',',':')) for s in steps) + '\n]}\n',encoding="utf8")
print(out, len(steps))
