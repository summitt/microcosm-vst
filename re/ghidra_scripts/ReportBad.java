import ghidra.app.script.GhidraScript;
import ghidra.program.model.listing.*;
import java.util.*;
public class ReportBad extends GhidraScript {
  public void run() throws Exception {
    Map<String,Integer> cnt = new TreeMap<>(); int n=0;
    Iterator<Bookmark> it = currentProgram.getBookmarkManager().getBookmarksIterator("Error");
    while (it.hasNext()) { Bookmark b = it.next(); n++;
      byte[] by = getBytes(b.getAddress(), 4);
      String k = String.format("%02x%02x", by[1]&0xff, by[0]&0xff);
      cnt.merge(k.substring(0,2), 1, Integer::sum);
      if (n < 40) println(b.getAddress() + " " + String.format("%02x %02x %02x %02x", by[0],by[1],by[2],by[3]) + " " + b.getComment());
    }
    println("total " + n + " byhi " + cnt);
  }
}
