# agent-render (temporary name)

3D scenes and Cycles renders controlled by agents through short commands. `agent-render help` lists them;
every reply is one JSON object.

    agent-render open path=scene.glb
    agent-render set target=camera position=[2,1,4] look_at=[0,0.5,0]
    agent-render render out=a.png

- `bridge/` C ABI over the Cycles 5.3.0 C++ API, built inside the unmodified Cycles build tree.
- `crates/scene` glTF, shapes, colour. `crates/engine` scene state and commands. `crates/cli` program and
  background process (named pipe for the current user only, ends after 10 idle minutes).
- `scripts/install.ps1` builds everything into `dist/`.
