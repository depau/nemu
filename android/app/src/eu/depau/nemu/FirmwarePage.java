package eu.depau.nemu;

import android.view.ViewGroup;
import android.widget.TextView;

/** The page with the firmware files, which new phones start from. */
final class FirmwarePage extends Page {
    FirmwarePage(MainActivity a, ViewGroup parent) {
        super(a, parent, "Firmware", R.layout.firmware);
        ((TextView) find(R.id.model)).setText(Firmware.NAME + ", " + Firmware.MODEL);
        firmwareChanged("");
    }

    @Override void firmwareChanged(String problems) {
        boolean ready = Firmware.missing(activity).isEmpty();
        ((TextView) find(R.id.about)).setText(Firmware.state(activity));
        TextView button = find(R.id.replace);
        button.setText(ready ? "Replace" : "Add");
        button.setOnClickListener(v ->
            activity.pick(ready ? MainActivity.REPLACE_FIRMWARE : MainActivity.ADD_FIRMWARE));
        problem(problems);
    }
}
