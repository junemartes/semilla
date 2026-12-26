"""Take the review data out of the offline report of `semilla intent review --html`: review_data.py REPORT.html OUT.json"""
import re
import sys
from pathlib import Path

found = re.search(r'<script[^>]*\bid="?intent-data"?[^>]*>(.*?)</script>', Path(sys.argv[1]).read_text(), re.S)
if not found:
    sys.exit("The report has no review data.")
Path(sys.argv[2]).write_text(found[1])
