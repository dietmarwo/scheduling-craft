from pathlib import Path
import re

def test_tutorial():
    source = (Path(__file__).parents[1] / "docs/tutorial.md").read_text()
    blocks = re.findall(r"```python\n(.*?)```", source, re.S)
    assert blocks
    for block in blocks:
        exec(block, {})
