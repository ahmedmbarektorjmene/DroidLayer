package com.example.andlinktest;

import android.app.Activity;
import android.os.Bundle;
import android.text.Editable;
import android.text.TextWatcher;
import android.util.Log;
import android.view.View;
import android.widget.Button;
import android.widget.EditText;
import android.widget.TextView;

public class MainActivity extends Activity {
    private static final String TAG = "AndlinkTest";
    private int clicks = 0;
    private TextView status;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        setContentView(R.layout.activity_main);
        status = (TextView) findViewById(R.id.text_status);
        EditText input = (EditText) findViewById(R.id.edit_input);
        input.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {
            }

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {
            }

            @Override
            public void afterTextChanged(Editable s) {
                String text = "Text: " + s.toString();
                status.setText(text);
                Log.i(TAG, text);
            }
        });
        Button button = (Button) findViewById(R.id.button_click);
        button.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                clicks++;
                String text = "Button clicked! Clicks: " + clicks;
                status.setText(text);
                Log.i(TAG, "button click " + clicks + ": " + text);
            }
        });
        Log.i(TAG, "MainActivity created in " + getPackageName());
    }

    @Override
    protected void onStart() {
        super.onStart();
        Log.i(TAG, "MainActivity started");
    }

    @Override
    protected void onResume() {
        super.onResume();
        Log.i(TAG, "MainActivity resumed");
    }

    @Override
    protected void onDestroy() {
        Log.i(TAG, "MainActivity destroyed");
        super.onDestroy();
    }
}
